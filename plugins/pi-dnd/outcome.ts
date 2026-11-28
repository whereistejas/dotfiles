import type { Outcome } from "./wire.ts";

/** A session entry, as much of it as a settle reads. */
export interface Entry {
	type: string;
	id: string;
	message?: { role: string; content?: unknown; stopReason?: string };
}

/** The newest assistant message on the branch. */
export function lastAnswer(branch: Entry[]): Entry | undefined {
	throw new Error("todo");
}

/**
 * How a run settled: its newest answer, or cancellation with whatever it answered before the abort. `before` is the
 * id of the newest answer when the run started, which belongs to an earlier run.
 */
export function outcome(branch: Entry[], before: string | undefined, aborted: boolean, transcript: string): Outcome {
	throw new Error("todo");
}

export function textOf(content: unknown): string {
	throw new Error("todo");
}
