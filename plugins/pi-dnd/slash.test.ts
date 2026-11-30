import assert from "node:assert/strict";
import test from "node:test";

import { slashCommand } from "./slash.ts";

test("/dnd alone shows the forest, and /dnd forget <name> forgets that actor", () => {
	const cases = [
		["", undefined],
		["  ", undefined],
		["forget scout", { forget: "scout" }],
		[" forget   scout ", { forget: "scout" }],
	] as const;

	for (const [args, expected] of cases) assert.deepEqual([args, slashCommand(args)], [args, expected]);
});

test("/dnd with anything else fails, naming what it takes", () => {
	for (const args of ["forget", "forget scout porter", "close scout", "list"]) {
		assert.throws(() => slashCommand(args), /\/dnd forget <name>/, args);
	}
});
