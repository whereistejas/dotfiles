import type { ActorId, Body, Envelope, Exit, MessageId, Outcome, PiLine } from "./wire.ts";

/** The part of pi the inbox uses: its ExtensionAPI's `sendMessage` and `appendEntry`. */
export interface InboxPi {
	/** Adds an entry the transcript can draw and the model never sees. */
	appendEntry(customType: string, data: Tick): void;
	sendMessage(message: { customType: string; content: string; display: true; details: Delivered }, options: { triggerTurn: boolean; deliverAs?: "steer" | "followUp" }): void;
}

/** The custom message types deliveries go in as: notices, which forks leave out, and everything else. */
export const NOTICE_TYPE = "dnd-notice";
export const MESSAGE_TYPE = "dnd-message";

/** The custom entry a golem's tick is shown as: drawn in the transcript, never sent to the model. */
export const TICK_TYPE = "dnd-tick";

/** A golem's settle as its maker's transcript shows it. */
export interface Tick {
	id: MessageId;
	/** The golem's name, as its envelope gives it (its id if it doesn't). */
	name: string;
	/** How the run ended: `answered`, or `cancelled` for a timeout or an abort. */
	state: string;
	/** What it answered, or what it answered before it was cancelled. */
	text: string;
}

/** What a delivery is: the kind of its body, a tick being shown apart. */
export type Kind = "input" | "request" | "reply" | "report" | "down" | "notice";

/** What the transcript shows a delivery by, kept in its custom message's details. */
export interface Delivered {
	id: MessageId;
	kind: Kind;
	/** Who it's from: the sender's name as its envelope gives it (its id if it doesn't), or for a down the actor that died. */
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
	/** Every message pi took, since the daemon delivers one again until it hears it was accepted. */
	private readonly taken = new Set<MessageId>();
	/** Messages handed to pi that haven't reached the conversation. */
	private readonly unseen = new Set<MessageId>();
	/** Deliveries waiting for a compaction to end, or undefined while pi takes messages. */
	private held: Envelope[] | undefined;

	constructor(pi: InboxPi, send: (line: PiLine) => void) {
		this.pi = pi;
		this.send = send;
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
		if ("tick" in body) {
			this.pi.appendEntry(TICK_TYPE, tickOf(envelope, body.tick));
			this.accept(id);
			return;
		}

		const message = { ...render({ ...envelope, body }), display: true as const };
		if ("notice" in body) {
			this.pi.sendMessage({ customType: NOTICE_TYPE, ...message }, { triggerTurn: false });
			this.accept(id);
			return;
		}

		// Starting a run can fail, and pi's abort and dequeue keys drop a queued message without a word, so a message
		// is taken only once it reaches the conversation.
		this.unseen.add(id);
		const whenBusy = "input" in body ? body.input.when_busy : "request" in body ? body.request.when_busy : "steer";
		this.pi.sendMessage({ customType: MESSAGE_TYPE, ...message }, { triggerTurn: true, deliverAs: whenBusy === "queue" ? "followUp" : "steer" });
	}
}

/** A delivery's text without the tag around it, as the transcript shows it. */
export function untagged(content: string): string {
	return TAGGED.exec(content)?.[2] ?? content;
}

/** What a golem's maker shows of one of its settles. */
function tickOf({ id, from, names }: Envelope, outcome: Outcome): Tick {
	const golem = typeof from === "string" ? from : from.actor;
	const text = "answered" in outcome ? outcome.answered.text : outcomeText(outcome);
	return { id, name: names?.[golem] ?? golem, state: stateOf(outcome), text };
}

/** The text the model reads for a delivery, and what the transcript shows it by. */
function render({ id, from, body, names }: Envelope & { body: Exclude<Body, { tick: Outcome }> }): { content: string; details: Delivered } {
	const sender = typeof from === "string" ? from : from.actor;
	const named = (actor: ActorId) => names?.[actor] ?? actor;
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
