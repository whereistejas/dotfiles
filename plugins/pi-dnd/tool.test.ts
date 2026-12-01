import assert from "node:assert/strict";
import test from "node:test";

import { type DndParams, describe, type Here, toCommand } from "./tool.ts";
import type { Actor } from "./wire.ts";

const here = (): Here & { forks: number } => {
	const counted = { cwd: "/repo", tools: ["read", "bash", "ffgrep", "fffind", "dnd"], forks: 0, fork: () => `/s/orc/forks/fork-${++counted.forks}.jsonl`, messageId: () => "m1" };
	return counted;
};

const none = { force_push: false, subagents: false, tools: "all" };

test("each action becomes its command", () => {
	const cases: [DndParams, unknown][] = [
		[
			{ action: "spawn", name: "scout", task: "find X" },
			{ spawn: { name: "scout", context: { fork: "/s/orc/forks/fork-1.jsonl" }, folder: { borrow: "/repo" }, task: { id: "m1", text: "find X", when_busy: "steer" }, caps: none } },
		],
		[
			{ action: "spawn", name: "port", task: "port X", fresh: true, write: true, model: "anthropic/claude:high", subagents: true, tools: ["read", "bash"] },
			{ spawn: { name: "port", context: "fresh", folder: { new_workspace: { from: "/repo" } }, model: "anthropic/claude:high", task: { id: "m1", text: "port X", when_busy: "steer" }, caps: { force_push: false, subagents: true, tools: { only: ["read", "bash"] } } } },
		],
		[{ action: "adopt", target: "goblin-75", force_push: true }, { adopt: { actor: "goblin-75", caps: { ...none, force_push: true } } }],
		[{ action: "free", target: "goblin-75" }, { free: "goblin-75" }],
		[{ action: "resume", target: "goblin-75" }, { resume: "goblin-75" }],
		[{ action: "send", target: "goblin-75", message: "skip the tests", when_busy: "queue" }, { send: { to: "goblin-75", message: { id: "m1", text: "skip the tests", when_busy: "queue" } } }],
		[{ action: "peek", target: "goblin-75" }, { peek: "goblin-75" }],
		[{ action: "list" }, { list: {} }],
		[
			{ action: "list", cwd: "../repo-scout", name: "shop-*", status: "live", under: "orc" },
			{ list: { cwd: "/repo-scout", name: "shop-*", status: "live", under: "orc" } },
		],
		[{ action: "list", cwd: "/code", name: " " }, { list: { cwd: "/code" } }],
		[{ action: "close", target: "goblin-75" }, { close: "goblin-75" }],
		[
			{ action: "golem", name: "watch", task: "check the build", model: "anthropic/claude-haiku-5-5:low" },
			{ golem: { name: "watch", task: "check the build", model: "anthropic/claude-haiku-5-5:low" } },
		],
		[
			{ action: "golem", name: "watch", task: "check the build", model: "anthropic/claude-haiku-5-5", every: "1m", timeout: " 45s ", until: "3h" },
			{ golem: { name: "watch", task: "check the build", model: "anthropic/claude-haiku-5-5", every: "1m", timeout: "45s", until: "3h" } },
		],
	];

	for (const [params, expected] of cases) {
		assert.deepEqual([params.action, toCommand(params, here())], [params.action, expected]);
	}
});

test("an action missing what it needs fails before anything is forked or sent", () => {
	const cases: [DndParams, RegExp][] = [
		[{ action: "spawn", task: "find X" }, /spawn needs a name/],
		[{ action: "spawn", name: "scout" }, /spawn needs a task/],
		[{ action: "send", target: "goblin-75" }, /send needs a message/],
		[{ action: "peek" }, /peek needs a target/],
		[{ action: "golem", task: "check", model: "a/b" }, /golem needs a name/],
		[{ action: "golem", name: "watch", model: "a/b" }, /golem needs a task/],
		[{ action: "golem", name: "watch", task: "check" }, /golem needs a model/],
		[{ action: "golem", name: "watch", task: "check", model: "a/b", every: "5" }, /every: "5" isn't a duration/],
		[{ action: "golem", name: "watch", task: "check", model: "a/b", timeout: "0s" }, /timeout: "0s" isn't a duration/],
		[{ action: "golem", name: "watch", task: "check", model: "a/b", until: "2d" }, /until: "2d" isn't a duration/],
	];

	for (const [params, expected] of cases) {
		const counted = here();
		assert.throws(() => toCommand(params, counted), expected);
		assert.equal(counted.forks, 0);
	}
});

test("a tools cap naming a tool pi doesn't have fails the call, naming the close match, before anything is forked", () => {
	const cases: [DndParams, RegExp][] = [
		[{ action: "spawn", name: "scout", task: "find X", tools: ["Read", "Bash"] }, /^Error: unknown tool `Read`; did you mean `read`\?\nunknown tool `Bash`; did you mean `bash`\?$/],
		[{ action: "spawn", name: "scout", task: "find X", fresh: true, tools: ["read", "grep"] }, /^Error: unknown tool `grep`\. Known tools: read, bash, ffgrep, fffind, dnd$/],
		[{ action: "adopt", target: "goblin-75", tools: ["FFGREP"] }, /^Error: unknown tool `FFGREP`; did you mean `ffgrep`\?$/],
	];

	for (const [params, expected] of cases) {
		const counted = here();
		assert.throws(() => toCommand(params, counted), (error) => expected.test(String(error)));
		assert.equal(counted.forks, 0);
	}
});

test("a tools cap of known tools, or none at all, passes as given", () => {
	const spawn = toCommand({ action: "spawn", name: "scout", task: "find X", tools: [] }, here());
	assert.deepEqual((spawn as { spawn: { caps: unknown } }).spawn.caps, { ...none, tools: { only: [] } });

	const adopt = toCommand({ action: "adopt", target: "goblin-75", tools: ["read", "dnd"] }, here());
	assert.deepEqual(adopt, { adopt: { actor: "goblin-75", caps: { ...none, tools: { only: ["read", "dnd"] } } } });
});

test("a refusal fails the call, and a listing names each actor's parent", () => {
	const orc: Actor = { id: "id-orc", name: "orc", session: "/s/orc.jsonl", place: { borrowed: "/repo" }, pane: "rex:block:1", supervision: "free", status: "running" };
	const goblin: Actor = {
		id: "id-goblin", name: "goblin-75", session: "/s/goblin.jsonl", place: { owned: { dir: "/repo-goblin-75", source: "/repo" } }, pane: "rex:block:2",
		supervision: { supervised: { parent: "id-orc", caps: { force_push: false, subagents: false, tools: "all" } } }, status: { dead: { code: 1, tail: [] } },
	};

	assert.throws(() => describe({ refused: "no actor named nobody" }, "peek"), /no actor named nobody/);
	const listing = describe({ actors: [{ ...orc, processes: 0 }, { ...goblin, processes: 0 }] }, "list");
	assert.match(listing, /^orc .*running.*free.*\/repo/m);
	assert.match(listing, /^goblin-75 .*dead.*goblin of orc.*\/repo-goblin-75/m);
	assert.match(describe({ actors: [{ ...goblin, status: "closed", processes: 0 }] }, "list"), /^goblin-75 .* closed /m);
});

test("a golem is listed with its maker, and making one is told apart from spawning a goblin", () => {
	const golem: Actor = {
		id: "id-watch", name: "watch", session: "/s/watch.jsonl", place: { borrowed: "/repo" }, pane: "rex:block:3",
		supervision: { golem: { maker: "id-orc", model: "anthropic/claude-haiku-5-5", prompt: "check", timeout: "30s", every: "5m", until: { secs_since_epoch: 7200, nanos_since_epoch: 0 }, next: { secs_since_epoch: 300, nanos_since_epoch: 0 } } },
		status: "idle",
	};
	const orc: Actor = { id: "id-orc", name: "orc", session: "/s/orc.jsonl", place: { borrowed: "/repo" }, pane: "rex:block:1", supervision: "free", status: "running" };

	assert.match(describe({ actors: [{ ...orc, processes: 0 }, { ...golem, processes: 0 }] }, "list"), /^watch .*idle.*golem of orc.*\/repo/m);
	assert.match(describe({ spawned: "id-watch" }, "golem"), /^Made golem id-watch\..*peek/);
	assert.match(describe({ spawned: "id-scout" }, "spawn"), /^Spawned id-scout\. Its reports arrive here/);
});
