import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { summaryOf } from "./summary.ts";

const title = (summary: string) => ({ type: "custom", customType: "window-title", data: { summary } });
const named = (name: string) => ({ type: "session_info", name });
const message = (text: string) => ({ type: "message", message: { role: "user", content: `${text} — ünïcödé ${"x".repeat(40)}` } });

function sessionFile(t: test.TestContext, entries: object[], ending = "\n"): string {
	const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pi-dnd-summary-"));
	t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
	const file = path.join(dir, "session.jsonl");
	fs.writeFileSync(file, entries.map((entry) => JSON.stringify(entry)).join("\n") + ending);
	return file;
}

test("a session is doing what its latest summary says, or else what its latest name says", (t) => {
	const cases: [string, object[], string | undefined][] = [
		["the latest summary", [title("Old work"), message("a"), title("New work"), message("b")], "New work"],
		["a summary over a newer name", [named("orc"), title("Ports X"), named("orc-2")], "Ports X"],
		["the latest name without a summary", [named("orc"), message("a"), named("orc-2"), message("b")], "orc-2"],
		["neither", [message("a")], undefined],
		["empty", [], undefined],
	];

	for (const [name, entries, expected] of cases) {
		assert.deepEqual([name, summaryOf(sessionFile(t, entries))], [name, expected]);
	}
});

test("a summary is found across chunk boundaries, far back and in the very first line", (t) => {
	const far = [title("Far back"), ...Array.from({ length: 50 }, (_, n) => message(`m${n}`))];
	for (const chunk of [7, 64, 1000]) {
		assert.deepEqual([chunk, summaryOf(sessionFile(t, far), chunk)], [chunk, "Far back"]);
		assert.deepEqual([chunk, summaryOf(sessionFile(t, far, ""), chunk)], [chunk, "Far back"]);
	}
});

test("a line that isn't JSON, like one pi is still writing, is skipped", (t) => {
	const file = sessionFile(t, [title("Ports X")]);
	fs.appendFileSync(file, '{"type":"custom","customType":"window-ti');

	assert.equal(summaryOf(file, 16), "Ports X");
});
