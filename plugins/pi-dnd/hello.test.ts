import assert from "node:assert/strict";
import test from "node:test";

import { actorName, paneOf } from "./hello.ts";

test("a pi's pane is its Rex block, else its nvim server", () => {
	const cases: [string, NodeJS.ProcessEnv, string | undefined][] = [
		["rex", { REX_BLOCK: "block:01a2", NVIM: "/run/orc.pipe" }, "rex:block:01a2"],
		["nvim", { NVIM: "/run/orc.pipe" }, "nvim:/run/orc.pipe"],
		["neither", {}, undefined],
	];

	for (const [name, env, expected] of cases) {
		assert.deepEqual([name, paneOf(env)], [name, expected]);
	}
});

test("a pi's name is its session name as one word, else its folder and short id", () => {
	const id = "01a20d51-6ee6-715e-835b-c0883aedcaee";
	const cases: [string | undefined, string][] = [
		["goblin-75", "goblin-75"],
		["Refactor  auth module", "Refactor-auth-module"],
		[undefined, "dotfiles-3aedcaee"],
	];

	for (const [sessionName, expected] of cases) {
		assert.deepEqual([sessionName, actorName(sessionName, "/build/dotfiles", id)], [sessionName, expected]);
	}
});
