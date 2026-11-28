import type { Body, Envelope, Exit, MessageId, Outcome, PiLine, Sender } from "./wire.ts";

/** The parts of pi's ExtensionAPI the inbox uses. */
export interface InboxPi {
	sendUserMessage(text: string, options: { deliverAs: "steer" | "followUp" }): void;
	sendMessage(message: { customType: string; content: string; display: boolean; details: { id: MessageId } }, options: { triggerTurn: false }): void;
}

export const NOTICE_TYPE = "dnd-notice";

/** The tags around what other actors and the daemon send, so the agent never takes it for the user speaking. */
export const REPORT_TAG = "goblin-report";
export const NOTICE_TAG = "goblin-notice";
export const MESSAGE_TAG = "session-message";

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
	/** Messages handed to pi that haven't reached the conversation, oldest first. */
	private readonly unseen: { id: MessageId; text: string }[] = [];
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

	/** pi ran its input hooks on a message, and queued it if `queued`; otherwise the run it starts may still fail. */
	input(text: string, queued: boolean): void {
		const message = this.unseen.find((waiting) => waiting.text === text && !this.taken.has(waiting.id));
		if (message && queued) this.accept(message.id);
	}

	/** A user message reached the conversation. */
	seen(text: string): void {
		const index = this.unseen.findIndex((message) => message.text === text);
		if (index < 0) return;
		const [{ id }] = this.unseen.splice(index, 1);
		if (!this.taken.has(id)) this.accept(id);
		this.send({ consumed: id });
	}

	private accept(id: MessageId) {
		this.taken.add(id);
		this.send({ accepted: id });
	}

	private handOver({ id, from, body }: Envelope) {
		const text = render(from, body);
		if ("notice" in body) {
			this.pi.sendMessage({ customType: NOTICE_TYPE, content: text, display: true, details: { id } }, { triggerTurn: false });
			this.accept(id);
			return;
		}

		// A message handed over before and never taken was lost on the way: this hand-over replaces it.
		const earlier = this.unseen.findIndex((message) => message.id === id);
		if (earlier >= 0) this.unseen.splice(earlier, 1);
		this.unseen.push({ id, text });

		const whenBusy = "input" in body ? body.input.when_busy : "request" in body ? body.request.when_busy : "steer";
		this.pi.sendUserMessage(text, { deliverAs: whenBusy === "queue" ? "followUp" : "steer" });
	}
}

function render(from: Sender, body: Body): string {
	const sender = typeof from === "string" ? from : from.actor;
	if ("input" in body) return body.input.text;
	if ("request" in body) {
		return tag(MESSAGE_TAG, { from: sender, kind: "request" }, `${body.request.text}\n\nYour answer at the end of this run goes back to them.`);
	}
	if ("reply" in body) return tag(MESSAGE_TAG, { from: sender, kind: "reply" }, outcomeText(body.reply.outcome));
	if ("report" in body) {
		const state = "answered" in body.report ? "answered" : "cancelled";
		return tag(REPORT_TAG, { from: sender, state }, outcomeText(body.report));
	}
	if ("down" in body) return tag(NOTICE_TAG, { actor: body.down.actor }, downText(body.down.exit));
	const notice = body.notice;
	const text =
		notice === "freed"
			? "You were freed: you answer to nobody now and run under no policy."
			: `You were adopted by ${notice.adopted.by}: you report to it at the end of every run.`;
	return tag(NOTICE_TAG, {}, text);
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
