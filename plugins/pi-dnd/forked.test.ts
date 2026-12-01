import assert from "node:assert/strict";
import test from "node:test";

import { FOREST_TYPE } from "./forest.ts";
import { type Entry, forkedPath } from "./forked.ts";
import { NOTICE_TYPE, TICK_TYPE } from "./inbox.ts";

function entry(id: string, fields: Partial<Entry>): Entry {
	return { type: "message", id, parentId: null, ...fields };
}

test("a fork leaves out the parent's notices, golem ticks and /dnd forests, and links what's left into one path", () => {
	const path = [
		entry("ask", { message: { role: "user", content: "plan it" } }),
		entry("forest", { type: "custom", customType: FOREST_TYPE }),
		entry("notice", { type: "custom_message", customType: NOTICE_TYPE }),
		entry("tick", { type: "custom", customType: TICK_TYPE }),
		entry("state", { type: "custom", customType: "another-extension" }),
		entry("answer", { message: { role: "assistant", content: [{ type: "text", text: "planned" }] } }),
	].map((e, i, all) => ({ ...e, parentId: i === 0 ? null : all[i - 1].id }));

	const kept = forkedPath(path).map(({ id, parentId }) => [id, parentId]);

	assert.deepEqual(kept, [
		["ask", null],
		["state", "ask"],
		["answer", "state"],
	]);
});
