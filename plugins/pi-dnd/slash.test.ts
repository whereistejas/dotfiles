import assert from "node:assert/strict";
import test from "node:test";

import { runSubcommand, slashCommand } from "./slash.ts";
import type { Response, UserCommand } from "./wire.ts";

test("/dnd lists through the filters given, and /dnd forget <name> forgets that actor", () => {
	const cases = [
		["", { list: {} }],
		["  ", { list: {} }],
		["--status dead", { list: { status: "dead" } }],
		["--cwd ../repo-scout --name shop-* --status live --under orc", { list: { cwd: "/code/repo-scout", name: "shop-*", status: "live", under: "orc" } }],
		["--under orc --cwd /elsewhere", { list: { cwd: "/elsewhere", under: "orc" } }],
		["forget scout", { forget: "scout" }],
		[" forget   scout ", { forget: "scout" }],
	] as const;

	for (const [args, expected] of cases) assert.deepEqual([args, slashCommand(args, "/code/repo")], [args, expected]);
});

test("/dnd with anything else fails, naming what it takes", () => {
	const usage = /\/dnd \[--cwd DIR\] \[--name GLOB\] \[--status S\] \[--under NAME\].*\/dnd forget <name>/;
	for (const args of ["forget", "forget scout porter", "close scout", "list", "--status asleep", "--cwd", "--colour red", "--name a --name b"]) {
		assert.throws(() => slashCommand(args, "/code/repo"), usage, args);
	}
});

test("a /dnd subcommand that fails says so naming dnd once", async () => {
	const down = new Error("the dnd daemon isn't running: nothing listens on /s/dnd.sock");
	const cases: [string, string, () => Promise<Response>, string][] = [
		["a refusal", "forget scout", async () => ({ refused: 'no actor is named "scout"' }), 'dnd refused: no actor is named "scout"'],
		["a daemon that's down", "forget scout", () => Promise.reject(down), down.message],
		[
			"a subcommand /dnd doesn't take",
			"close scout",
			() => assert.fail("nothing is sent"),
			"use /dnd [--cwd DIR] [--name GLOB] [--status S] [--under NAME] to show the actors (S is live, running, idle or dead), or /dnd forget <name> to drop a dead one",
		],
	];

	for (const [name, args, send, text] of cases) {
		assert.deepEqual([name, await runSubcommand(args, "/code/repo", send)], [name, { text, level: "warning" }]);
	}
});

test("a /dnd subcommand the daemon carries out says so, and a list is left to the caller to show as the forest", async () => {
	const sent: UserCommand[] = [];
	const notice = await runSubcommand("forget scout", "/code/repo", async (command) => {
		sent.push(command);
		return "done";
	});
	assert.deepEqual([sent, notice], [[{ forget: "scout" }], { text: "dnd: Done.", level: "info" }]);

	assert.deepEqual(await runSubcommand("--status dead", "/code/repo", () => assert.fail("nothing is sent")), { list: { status: "dead" } });
});
