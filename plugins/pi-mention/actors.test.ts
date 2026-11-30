import assert from "node:assert/strict";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { dndSocket, listActors, liveActors } from "./actors.ts";
import { fakeDnd, listed, supervised } from "./fake-dnd.ts";

test("liveActors offers the live actors but this session, by name, with the folder each works in", () => {
	const response = {
		actors: [
			listed("scout", { supervision: supervised, status: "running" }),
			listed("orc"),
			listed("goblin-75-loan", { place: { owned: { dir: "/work/repo-goblin-75", source: "/work/repo" } }, supervision: supervised, status: "starting" }),
			listed("gone", { status: { dead: { code: 1, tail: [] } } }),
			listed("other-orc"),
		],
	};
	assert.deepEqual(liveActors(response, "/sessions/orc.jsonl"), [
		{ name: "goblin-75-loan", folder: "/work/repo-goblin-75", free: false },
		{ name: "other-orc", folder: "/work/other-orc", free: true },
		{ name: "scout", folder: "/work/scout", free: false },
	]);
});

test("liveActors offers none for a response that lists no actors", () => {
	assert.deepEqual(liveActors({ refused: "no" }, undefined), []);
	assert.deepEqual(liveActors("done", undefined), []);
	assert.deepEqual(liveActors(undefined, undefined), []);
});

test("listActors asks the daemon for its list", async (t) => {
	const dnd = await fakeDnd(JSON.stringify({ actors: [listed("orc"), listed("scout")] }));
	t.after(dnd.close);
	assert.deepEqual(await listActors(dnd.socket, "/sessions/orc.jsonl", 1_000), [{ name: "scout", folder: "/work/scout", free: true }]);
	assert.deepEqual(dnd.lines, ['{"command":"list"}']);
});

test("listActors offers none when no daemon runs, it answers garbage, or it doesn't answer in time", async (t) => {
	const garbage = await fakeDnd("not json");
	const silent = await fakeDnd(undefined);
	t.after(() => {
		garbage.close();
		silent.close();
	});

	assert.deepEqual(await listActors(path.join(os.tmpdir(), "pi-mention-no-dnd", "dnd.sock"), undefined, 1_000), []);
	assert.deepEqual(await listActors(garbage.socket, undefined, 1_000), []);
	const started = Date.now();
	assert.deepEqual(await listActors(silent.socket, undefined, 50), []);
	assert.ok(Date.now() - started < 1_000);
});

test("dndSocket is $DND_SOCKET, else the daemon's default", (t) => {
	const previous = process.env.DND_SOCKET;
	t.after(() => {
		if (previous === undefined) delete process.env.DND_SOCKET;
		else process.env.DND_SOCKET = previous;
	});
	process.env.DND_SOCKET = "/run/dnd.sock";
	assert.equal(dndSocket(), "/run/dnd.sock");
	delete process.env.DND_SOCKET;
	assert.equal(dndSocket(), path.join(os.homedir(), ".local", "state", "dnd", "dnd.sock"));
});
