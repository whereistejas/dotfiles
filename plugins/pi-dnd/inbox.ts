import type { Envelope, MessageId, PiLine } from "./wire.ts";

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
 * Consumed once it reaches the conversation, which is when the model sees it.
 */
export class Inbox {
	constructor(pi: InboxPi, send: (line: PiLine) => void) {
		throw new Error("todo");
	}

	deliver(envelope: Envelope): void {
		throw new Error("todo");
	}

	/** A user message reached the conversation. */
	seen(text: string): void {
		throw new Error("todo");
	}
}
