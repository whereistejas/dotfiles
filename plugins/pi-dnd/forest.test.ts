import assert from "node:assert/strict";
import test from "node:test";

import { footerStatus, forestLines, type Paint, type Row } from "./forest.ts";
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

const golem = (name: string, maker: string, status: Status = "idle"): Listed => ({
	...actor(name),
	supervision: { golem: { maker, model: "anthropic/claude-haiku-5-5", prompt: "check", timeout: "30s", every: "5m", until: { secs_since_epoch: 7200, nanos_since_epoch: 0 }, next: { secs_since_epoch: 300, nanos_since_epoch: 0 } } },
	status,
});

const dead: Status = { dead: { code: 1, tail: [] } };

const plain: Paint = (_tone, text) => text;

/** The name column of each line: what comes before the status. */
const names = (lines: string[]) => lines.map((line) => line.split(/ +(?:running|starting|idle)/)[0]);

test("the footer counts the actor's own goblins and golems apart, each only while it isn't dead, and leaves out a zero", () => {
	const actors = [
		actor("orc"),
		actor("scout", "orc", "running"),
		actor("porter", "orc", "starting"),
		actor("gone", "orc", dead),
		actor("shut", "orc", "closed"),
		actor("grandgoblin", "scout"),
		actor("other"),
		actor("stranger", "other"),
		golem("watch", "orc", "running"),
		golem("tail", "orc"),
		golem("old", "orc", dead),
		golem("shut", "orc", "closed"),
		golem("scout-watch", "scout"),
		golem("lonely", "other"),
	];
	const cases: [string, string | undefined][] = [
		["orc", "🔴 2 🟡 2"],
		["scout", "🔴 1 🟡 1"],
		["other", "🔴 1 🟡 1"],
		["grandgoblin", undefined],
		["nobody", undefined],
	];

	for (const [me, expected] of cases) {
		assert.deepEqual([me, footerStatus(actors, me)], [me, expected]);
	}
	assert.equal(footerStatus([actor("orc"), golem("watch", "orc")], "orc"), "🟡 1");
	assert.equal(footerStatus([actor("orc"), actor("scout", "orc")], "orc"), "🔴 1");
});

test("a golem is drawn under its maker behind 🟡", () => {
	const rows: Row[] = [
		{ actor: actor("orc", undefined, "running"), doing: undefined },
		{ actor: actor("scout", "orc"), doing: undefined },
		{ actor: golem("watch", "orc"), doing: "Checks the build" },
	];

	assert.deepEqual(names(forestLines(rows, "orc", 200, plain)), ["⚫ orc", "├─ 🔴 scout", "└─ 🟡 watch"]);
});

test("the forest aligns each actor's name under its Orc, status, folder and what it's doing, with its background processes", () => {
	const rows: Row[] = [
		{ actor: actor("orc", undefined, "running", "/build/dotfiles"), doing: "Plans the goblin count" },
		{ actor: { ...actor("docs", "orc"), place: { owned: { dir: "/build/dotfiles-docs", source: "/build/dotfiles" } } }, doing: undefined },
		{ actor: actor("scout", "docs", "starting", "/build/dotfiles", 2), doing: undefined },
		{ actor: actor("porter", "orc", "idle", "/build/porter", 1), doing: "Ports X" },
		{ actor: actor("other", undefined, "idle", "/build/garden-tool"), doing: "Restores config" },
	];

	assert.deepEqual(forestLines(rows, "orc", 200, plain), [
		"⚫ orc          running   dotfiles       Plans the goblin count",
		"├─ 🔴 docs      idle      dotfiles-docs",
		"│  └─ 🔴 scout  starting  dotfiles       · 2 bg",
		"└─ 🔴 porter    idle      porter         Ports X · 1 bg",
		"⚫ other        idle      garden-tool    Restores config",
	]);
});

test("a goblin hangs off its Orc's last sibling on blank space, off any other on a rule", () => {
	const parents: Record<string, string> = { a: "orc", a1: "a", b: "orc", b1: "b", b2: "b1" };
	const rows: Row[] = ["orc", "a", "a1", "b", "b1", "b2"].map((name) => ({ actor: actor(name, parents[name]), doing: undefined }));

	assert.deepEqual(names(forestLines(rows, "orc", 200, plain)), ["⚫ orc", "├─ 🔴 a", "│  └─ 🔴 a1", "└─ 🔴 b", "   └─ 🔴 b1", "      └─ 🔴 b2"]);
});

test("the tree and the branch holding the caller come first, the rest keep their order", () => {
	const parents: Record<string, string> = { a: "first", b: "mine", me: "mine", c: "mine" };
	const rows: Row[] = ["first", "a", "b", "mine", "me", "c"].map((name) => ({ actor: actor(name, parents[name]), doing: undefined }));

	assert.deepEqual(names(forestLines(rows, "me", 200, plain)), ["⚫ mine", "├─ 🔴 me", "├─ 🔴 b", "└─ 🔴 c", "⚫ first", "└─ 🔴 a"]);
});

test("a goblin whose Orc isn't listed is shown as a root of its own", () => {
	const rows: Row[] = [{ actor: actor("orphan", "elsewhere"), doing: undefined }];

	assert.deepEqual(forestLines(rows, "me", 200, plain), ["🔴 orphan  idle  orphan"]);
});

test("the dead and the closed fold into one line at the bottom, and a goblin whose Orc is dead becomes a root", () => {
	const rows: Row[] = [
		{ actor: actor("orc", undefined, "running"), doing: undefined },
		{ actor: actor("scout", "orc", dead), doing: "Was scouting" },
		{ actor: actor("keeper", "orc"), doing: undefined },
		{ actor: actor("child", "scout"), doing: undefined },
		{ actor: actor("gone", undefined, dead), doing: undefined },
		{ actor: actor("shut", "orc", "closed"), doing: undefined },
	];

	assert.deepEqual(names(forestLines(rows, "orc", 200, plain)), ["⚫ orc", "└─ 🔴 keeper", "🔴 child", "  3 dead: scout, gone, shut"]);
});

test("the line of dead names as many as fit the width, whole", () => {
	const rows: Row[] = ["alpha", "bravo", "charlie", "delta", "echo"].map((name) => ({ actor: actor(name, undefined, dead), doing: undefined }));
	const cases: [number, string][] = [
		[44, "  5 dead: alpha, bravo, charlie, delta, echo"],
		[41, "  5 dead: alpha, bravo, charlie, delta, …"],
		[40, "  5 dead: alpha, bravo, charlie, …"],
		[8, "  5 dea…"],
	];

	for (const [width, expected] of cases) {
		assert.deepEqual([width, forestLines(rows, "me", width, plain)], [width, [expected]]);
	}
});

test("what an actor is doing is cut to the width, before its background processes and the columns", () => {
	const doing = "Plans the goblin count";
	const cases: [number, number, string][] = [
		[44, 0, "⚫ orc  running  orc  Plans the goblin count"],
		[43, 0, "⚫ orc  running  orc  Plans the goblin cou…"],
		[30, 0, "⚫ orc  running  orc  Plans t…"],
		[44, 2, "⚫ orc  running  orc  Plans the gobl… · 2 bg"],
		[12, 0, "⚫ orc  run…"],
	];

	for (const [width, processes, expected] of cases) {
		const rows: Row[] = [{ actor: actor("orc", undefined, "running", "/build/orc", processes), doing }];
		assert.deepEqual([width, processes, forestLines(rows, "orc", width, plain)], [width, processes, [expected]]);
	}
});

test("running and starting are painted in their tones, idle stays plain, and the dead line is dimmed", () => {
	const rows: Row[] = [
		{ actor: actor("orc", undefined, "running"), doing: undefined },
		{ actor: actor("scout", "orc", "starting"), doing: undefined },
		{ actor: actor("porter", "orc", "idle"), doing: undefined },
		{ actor: actor("gone", "orc", dead), doing: undefined },
	];
	const tags: Paint = (tone, text) => `<${tone}>${text}</${tone}>`;

	assert.deepEqual(forestLines(rows, "orc", 200, tags), [
		"⚫ orc        <running>running</running>   orc",
		"├─ 🔴 scout   <starting>starting</starting>  scout",
		"└─ 🔴 porter  idle      porter",
		"<dead>  1 dead: gone</dead>",
	]);
});
