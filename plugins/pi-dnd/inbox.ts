import type { ActorId, Envelope, Exit, MessageId, Outcome, PiLine } from "./wire.ts";

/** The parts of pi the inbox uses: its ExtensionAPI's `sendMessage`, and its context's `isIdle`. */
export interface InboxPi {
	sendMessage(message: { customType: string; content: string; display: true; details: Delivered }, options: { triggerTurn: boolean; deliverAs?: "steer" | "followUp" }): void;
	/** Whether pi runs nothing, so that a message it's handed starts a run instead of waiting in its queue. */
	isIdle(): boolean;
}

/** The custom message types deliveries go in as: notices, which forks leave out, and everything else. */
export const NOTICE_TYPE = "dnd-notice";
export const MESSAGE_TYPE = "dnd-message";

/** What a delivery is: the kind of its body. */
export type Kind = "input" | "request" | "reply" | "report" | "down" | "notice";

/** What the transcript shows a delivery by, kept in its custom message's details. */
export interface Delivered {
	id: MessageId;
	kind: Kind;
	/** Who it's from: the sender's name as `list` last gave it (its id until then), or for a down the actor that died. */
	name: string;
	/** How it ended: `answered` or `cancelled` for a report or reply, the exit for a down. */
	state?: string;
}

/** The tags around what other actors and the daemon send, so the agent never takes it for the user speaking. */
export const REPORT_TAG = "goblin-report";
export const NOTICE_TAG = "goblin-notice";
export const MESSAGE_TAG = "session-message";
/** A delivery's text in one of the tags, which it takes as its second group. */
const TAGGED = new RegExp(`^<(${REPORT_TAG}|${NOTICE_TAG}|${MESSAGE_TAG})\\b[^>]*>\\n([\\s\\S]*)\\n</\\1>$`);

/**
 * Turns the messages the daemon delivers into pi messages and acknowledges them: Accepted once pi takes one, and
 * Consumed once it reaches the conversation, which is when the model sees it. A message pi never takes stays unacked,
 * so the daemon delivers it again on the next hello.
 */
export class Inbox {
	private readonly pi: InboxPi;
	private readonly send: (line: PiLine) => void;
	private readonly nameOf: (actor: ActorId) => string | undefined;
	/** Every message pi took, since the daemon delivers one again until it hears it was accepted. */
	private readonly taken = new Set<MessageId>();
	/** Messages handed to pi that haven't reached the conversation. */
	private readonly unseen = new Set<MessageId>();
	/** Deliveries waiting for a compaction to end, or undefined while pi takes messages. */
	private held: Envelope[] | undefined;

	constructor(pi: InboxPi, send: (line: PiLine) => void, nameOf: (actor: ActorId) => string | undefined) {
		this.pi = pi;
		this.send = send;
		this.nameOf = nameOf;
	}

	deliver(envelope: Envelope): void {
		const { id } = envelope;
		if (this.taken.has(id)) this.send({ accepted: id });
		else if (this.held) {
			if (!this.held.some((waiting) => waiting.id === id)) this.held.push(envelope);
		} else this.handOver(envelope);
	}

	/** pi is compacting, and would refuse a message: deliveries wait until it's done. */
	hold(): void {
		this.held ??= [];
	}

	/** pi is done compacting: the deliveries that waited go to pi. */
	release(): void {
		const waiting = this.held ?? [];
		this.held = undefined;
		for (const envelope of waiting) this.handOver(envelope);
	}

	/** The custom message of the delivery `id` reached the conversation. */
	seen(id: MessageId): void {
		if (!this.unseen.delete(id)) return;
		if (!this.taken.has(id)) this.accept(id);
		this.send({ consumed: id });
	}

	private accept(id: MessageId) {
		this.taken.add(id);
		this.send({ accepted: id });
	}

	private handOver(envelope: Envelope) {
		const { id, body } = envelope;
		const message = { ...render(envelope, this.nameOf), display: true as const };
		if ("notice" in body) {
			this.pi.sendMessage({ customType: NOTICE_TYPE, ...message }, { triggerTurn: false });
			this.accept(id);
			return;
		}

		// An idle pi starts a run with the message, which can still fail; a busy one queues it on the spot.
		const queued = !this.pi.isIdle();
		this.unseen.add(id);
		const whenBusy = "input" in body ? body.input.when_busy : "request" in body ? body.request.when_busy : "steer";
		this.pi.sendMessage({ customType: MESSAGE_TYPE, ...message }, { triggerTurn: true, deliverAs: whenBusy === "queue" ? "followUp" : "steer" });
		if (queued) this.accept(id);
	}
}

/** A delivery's text without the tag around it, as the transcript shows it. */
export function untagged(content: string): string {
	return TAGGED.exec(content)?.[2] ?? content;
}

/** The text the model reads for a delivery, and what the transcript shows it by. */
function render({ id, from, body }: Envelope, nameOf: (actor: ActorId) => string | undefined): { content: string; details: Delivered } {
	const sender = typeof from === "string" ? from : from.actor;
	const named = (actor: ActorId) => nameOf(actor) ?? actor;
	const name = typeof from === "string" ? from : named(from.actor);

	if ("input" in body) return { content: body.input.text, details: { id, kind: "input", name } };
	if ("request" in body) {
		const content = tag(MESSAGE_TAG, { from: sender, kind: "request" }, `${body.request.text}\n\nYour answer at the end of this run goes back to them.`);
		return { content, details: { id, kind: "request", name } };
	}
	if ("reply" in body) {
		const { outcome } = body.reply;
		return { content: tag(MESSAGE_TAG, { from: sender, kind: "reply" }, outcomeText(outcome)), details: { id, kind: "reply", name, state: stateOf(outcome) } };
	}
	if ("report" in body) {
		const state = stateOf(body.report);
		return { content: tag(REPORT_TAG, { from: sender, state }, outcomeText(body.report)), details: { id, kind: "report", name, state } };
	}
	if ("down" in body) {
		const { actor, exit } = body.down;
		const state = exit.code === null ? "killed" : `exit ${exit.code}`;
		return { content: tag(NOTICE_TAG, { actor }, downText(exit)), details: { id, kind: "down", name: named(actor), state } };
	}

	const notice = body.notice;
	const text =
		notice === "freed"
			? "You were freed: you answer to nobody now and run under no policy."
			: `You were adopted by ${notice.adopted.by}: you report to it at the end of every run.`;
	return { content: tag(NOTICE_TAG, {}, text), details: { id, kind: "notice", name } };
}

function stateOf(outcome: Outcome): string {
	return "answered" in outcome ? "answered" : "cancelled";
}

function outcomeText(outcome: Outcome): string {
	if ("answered" in outcome) return `${outcome.answered.text}\n\nFull transcript: ${outcome.answered.transcript}`;
	const partial = outcome.cancelled.partial;
	return partial ? `Cancelled; work may be incomplete. Partial output:\n${partial}` : "Cancelled before answering.";
}

function downText(exit: Exit): string {
	const how = exit.code === null ? "was killed" : `exited with code ${exit.code}`;
	return exit.tail.length > 0 ? `Its pi ${how}. Its last output:\n${exit.tail.join("\n")}` : `Its pi ${how}.`;
}

function tag(name: string, attributes: Record<string, string>, text: string): string {
	const attrs = Object.entries(attributes).map(([key, value]) => ` ${key}="${value}"`).join("");
	return `<${name}${attrs}>\n${text}\n</${name}>`;
}
