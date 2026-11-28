import assert from "node:assert/strict";
import test from "node:test";

import { type Entry, outcome } from "./outcome.ts";

const TRANSCRIPT = "/s/goblin.jsonl";

const assistant = (id: string, text: string, stopReason = "stop"): Entry => ({
	type: "message",
	id,
	message: { role: "assistant", content: text ? [{ type: "text", text }] : [], stopReason },
});

const user = (id: string): Entry => ({ type: "message", id, message: { role: "user", content: "go on" } });

test("a settle reports the run's own answer, never one from before it", () => {
	const earlier = assistant("a0", "Earlier task done");
	const cases: [string, Entry[], boolean, unknown][] = [
		["answered", [earlier, user("u1"), assistant("a1", "Finished")], false, { answered: { text: "Finished", transcript: TRANSCRIPT } }],
		["answered without text", [earlier, assistant("a1", "", "error")], false, { answered: { text: "(no text; stop reason: error)", transcript: TRANSCRIPT } }],
		["cancelled midway", [earlier, user("u1"), assistant("a1", "Half done")], true, { cancelled: { partial: "Half done" } }],
		["cancelled before answering", [earlier, user("u1")], true, { cancelled: { partial: null } }],
	];

	for (const [name, branch, aborted, expected] of cases) {
		assert.deepEqual([name, outcome(branch, "a0", aborted, TRANSCRIPT)], [name, expected]);
	}
});
