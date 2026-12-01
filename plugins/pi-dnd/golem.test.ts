import assert from "node:assert/strict";
import test from "node:test";

import { golemOf, holdsModel, lockedModel, timeoutMs } from "./golem.ts";
import type { Golem, Supervision } from "./wire.ts";

const golem = (fields: Partial<Golem> = {}): Golem => ({
	maker: "orc",
	model: "anthropic/claude-haiku-5-5:low",
	prompt: "check the build",
	timeout: "30s",
	every: "5m",
	until: { secs_since_epoch: 7200, nanos_since_epoch: 0 },
	next: { secs_since_epoch: 300, nanos_since_epoch: 0 },
	...fields,
});

test("only a golem's supervision makes a golem, and its timeout is in milliseconds", () => {
	const cases: [string, Supervision, Golem | undefined][] = [
		["free", "free", undefined],
		["a goblin", { supervised: { parent: "orc", caps: { force_push: false, subagents: false, tools: "all" } } }, undefined],
		["a golem", { golem: golem() }, golem()],
	];

	for (const [name, supervision, expected] of cases) {
		assert.deepEqual([name, golemOf(supervision)], [name, expected]);
	}
	assert.deepEqual([timeoutMs(golem()), timeoutMs(golem({ timeout: "2m" }))], [30_000, 120_000]);
});

test("a golem's model is its provider and id, whatever thinking level it was given", () => {
	const cases: [string, { provider: string; id: string }][] = [
		["anthropic/claude-haiku-5-5", { provider: "anthropic", id: "claude-haiku-5-5" }],
		["anthropic/claude-haiku-5-5:low", { provider: "anthropic", id: "claude-haiku-5-5" }],
		["bedrock/anthropic.claude-v1:0", { provider: "bedrock", id: "anthropic.claude-v1:0" }],
		["openrouter/anthropic/claude:high", { provider: "openrouter", id: "anthropic/claude" }],
	];

	for (const [text, expected] of cases) {
		assert.deepEqual([text, lockedModel(text)], [text, expected]);
	}
});

test("only the golem's own model keeps it, and its thinking level may change", () => {
	const locked = "anthropic/claude-haiku-5-5:low";
	const cases: [string, { provider: string; id: string }, boolean][] = [
		["its model", { provider: "anthropic", id: "claude-haiku-5-5" }, true],
		["another id", { provider: "anthropic", id: "claude-opus-4-5" }, false],
		["another provider", { provider: "bedrock", id: "claude-haiku-5-5" }, false],
	];

	for (const [name, model, holds] of cases) {
		assert.deepEqual([name, holdsModel(locked, model)], [name, holds]);
	}
});
