import type { Outcome } from "./wire.ts";

/** A session entry, as much of it as a settle reads. */
export interface Entry {
	type: string;
	id: string;
	message?: { role: string; content?: unknown; stopReason?: string };
}

type Block = { type: string; text?: string };

/** The newest assistant message on the branch. */
export function lastAnswer(branch: Entry[]): Entry | undefined {
	return branch.findLast((entry) => entry.type === "message" && entry.message?.role === "assistant");
}

/**
 * How a run settled: its newest answer, or cancellation with whatever it answered before the abort. `before` is the
 * id of the newest answer when the run started, which belongs to an earlier run.
 */
export function outcome(branch: Entry[], before: string | undefined, aborted: boolean, transcript: string): Outcome {
	const last = lastAnswer(branch);
	const own = last && last.id !== before ? last : undefined;
	const text = own ? textOf(own.message?.content) : "";

	if (aborted) return { cancelled: { partial: text || null } };
	return { answered: { text: text || `(no text; stop reason: ${own?.message?.stopReason ?? "none"})`, transcript } };
}

export function textOf(content: unknown): string {
	if (typeof content === "string") return content;
	if (!Array.isArray(content)) return "";
	return (content as Block[]).flatMap((b) => (b.type === "text" && b.text !== undefined ? [b.text] : [])).join("\n");
}
