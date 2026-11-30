import assert from "node:assert/strict";
import test from "node:test";

import { slashCommand } from "./slash.ts";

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
