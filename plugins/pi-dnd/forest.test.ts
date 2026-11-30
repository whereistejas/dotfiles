import assert from "node:assert/strict";
import test from "node:test";

import { forestLines, goblinStatus, type Row } from "./forest.ts";
import type { Listed, Status } from "./wire.ts";

const none = { force_push: false, subagents: false, tools: "all" as const };

const actor = (name: string, parent?: string, status: Status = "idle", folder = `/build/${name}`, processes = 0): Listed => ({
	id: name,
	name,
	session: `/s/${name}.jsonl`,
	place: { borrowed: folder },
	pane: `rex:block:${name}`,
	supervision: parent ? { supervised: { parent, caps: none } } : "free",
	status,
	processes,
});

const dead: Status = { dead: { code: 1, tail: [] } };

test("the goblin status counts only the actor's own goblins that aren't dead", () => {
	const actors = [
		actor("orc"),
		actor("scout", "orc", "running"),
		actor("porter", "orc", "starting"),
		actor("gone", "orc", dead),
		actor("grandgoblin", "scout"),
		actor("other"),
		actor("stranger", "other"),
	];
	const cases: [string, string | undefined][] = [
		["orc", "🔴 2"],
		["scout", "🔴 1"],
		["grandgoblin", undefined],
		["nobody", undefined],
	];

	for (const [me, expected] of cases) {
		assert.deepEqual([me, goblinStatus(actors, me)], [me, expected]);
	}
});

test("the forest shows each actor under its Orc, with its status, folder and what it's doing", () => {
	const rows: Row[] = [
		{ actor: actor("orc", undefined, "running", "/build/dotfiles"), doing: "Plans the goblin count" },
		{ actor: { ...actor("docs", "orc"), place: { owned: { dir: "/build/dotfiles-docs", source: "/build/dotfiles" } } }, doing: undefined },
		{ actor: actor("gone", "docs", dead, "/build/dotfiles-docs"), doing: "Was porting X" },
	];

	assert.deepEqual(forestLines(rows, "orc"), [
		"⚫ orc · running · dotfiles · Plans the goblin count",
		"  🔴 docs · idle · dotfiles-docs",
		"    🔴 gone · dead · dotfiles-docs · Was porting X",
	]);
});

test("the tree and the branch holding the caller come first, the rest keep their order", () => {
	const rows: Row[] = ["first", "a", "b", "mine", "me", "c"].map((name) => ({ actor: actor(name, { a: "first", b: "mine", me: "mine", c: "mine" }[name]), doing: undefined }));

	assert.deepEqual(
		forestLines(rows, "me").map((line) => line.split(" · ")[0]),
		["⚫ mine", "  🔴 me", "  🔴 b", "  🔴 c", "⚫ first", "  🔴 a"],
	);
});

test("a goblin whose Orc isn't listed is shown as a root of its own", () => {
	const rows: Row[] = [{ actor: actor("orphan", "elsewhere"), doing: undefined }];

	assert.deepEqual(forestLines(rows, "me"), ["🔴 orphan · idle · orphan"]);
});

test("an actor with background processes shows how many", () => {
	const rows: Row[] = [
		{ actor: actor("orc", undefined, "running", "/build/orc", 2), doing: "Builds" },
		{ actor: actor("scout", "orc", "idle", "/build/scout", 1), doing: undefined },
	];

	assert.deepEqual(forestLines(rows, "orc"), ["⚫ orc · running · orc · Builds · 2 bg", "  🔴 scout · idle · scout · 1 bg"]);
});
