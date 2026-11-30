import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";

import { Connection, type Pushed, userCommand } from "./connection.ts";
import { FakeDaemon, tempSocket } from "./fake-daemon.ts";
import type { Hello } from "./wire.ts";

const hello: Hello = { actor: "01a20d51-6ee6-715e-835b-c0883aedcaee", name: "orc", session: "/s/orc.jsonl", cwd: "/repo", pane: "rex:block:1", pid: 4242 };

function connect(socket: string, onLine: (line: Pushed) => void = () => {}): Connection {
	const connection = new Connection({ socket, hello: () => hello, onLine, backoff: { first: 10, max: 40 } });
	connection.start();
	return connection;
}

test("a pi says hello first, and again once a stopped daemon is back", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const first = await FakeDaemon.listen(socket);
	t.after(() => first.close());
	const connection = connect(socket);
	t.after(() => connection.stop());
	assert.deepEqual(await first.received(1), [{ pi: hello }]);
	await first.close();

	const second = await FakeDaemon.listen(socket);
	t.after(() => second.close());
	assert.deepEqual(await second.received(1), [{ pi: hello }]);
});

test("a pi that starts before the daemon connects once it's up", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const connection = connect(socket);
	t.after(() => connection.stop());
	await new Promise((resolve) => setTimeout(resolve, 30));
	const daemon = await FakeDaemon.listen(socket);
	t.after(() => daemon.close());
	assert.deepEqual(await daemon.received(1), [{ pi: hello }]);
});

test("lines sent while the daemon is down go out after the next hello", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const connection = connect(socket);
	t.after(() => connection.stop());
	connection.send({ accepted: "m1" });
	connection.send({ consumed: "m1" });
	const daemon = await FakeDaemon.listen(socket);
	t.after(() => daemon.close());
	assert.deepEqual(await daemon.received(3), [{ pi: hello }, { accepted: "m1" }, { consumed: "m1" }]);
});

test("commands get the daemon's responses in the order they were sent", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const daemon = await FakeDaemon.listen(socket, (line) => {
		const command = (line as { command?: unknown }).command;
		if (command === "list") return { response: { actors: [] } };
		if (command) return { response: { refused: "no such actor" } };
	});
	t.after(() => daemon.close());
	const connection = connect(socket);
	t.after(() => connection.stop());
	await daemon.received(1);

	const responses = await Promise.all([connection.command("list"), connection.command({ peek: "nobody" })]);
	assert.deepEqual(responses, [{ actors: [] }, { refused: "no such actor" }]);
});

test("a command fails at once while the daemon is down", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const connection = connect(socket);
	t.after(() => connection.stop());
	await assert.rejects(connection.command("list"), /dnd daemon isn't running/);
});

test("a command waiting when the daemon goes away fails", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const daemon = await FakeDaemon.listen(socket);
	t.after(() => daemon.close());
	const connection = connect(socket);
	t.after(() => connection.stop());
	await daemon.received(1);

	const listing = connection.command("list");
	await daemon.received(2);
	await daemon.close();
	await assert.rejects(listing, /went away/);
});

test("every line but a response goes to the handler", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const daemon = await FakeDaemon.listen(socket);
	t.after(() => daemon.close());
	const lines: Pushed[] = [];
	const connection = connect(socket, (line) => lines.push(line));
	t.after(() => connection.stop());
	await daemon.received(1);

	daemon.push({ supervision: "free" });
	daemon.push({ renamed: "orc-2" });
	await new Promise((resolve) => setTimeout(resolve, 30));
	assert.deepEqual(lines, [{ supervision: "free" }, { renamed: "orc-2" }]);
});

test("once the hello and the lines that waited are out, the pi hears it's connected, on every connect", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const first = await FakeDaemon.listen(socket);
	t.after(() => first.close());
	const connection = new Connection({
		socket,
		hello: () => hello,
		onLine: () => {},
		onConnect: () => connection.send({ consumed: "after-hello" }),
		backoff: { first: 10, max: 40 },
	});
	t.after(() => connection.stop());
	connection.send({ accepted: "m1" });
	connection.start();
	assert.deepEqual(await first.received(3), [{ pi: hello }, { accepted: "m1" }, { consumed: "after-hello" }]);
	await first.close();

	const second = await FakeDaemon.listen(socket);
	t.after(() => second.close());
	assert.deepEqual(await second.received(2), [{ pi: hello }, { consumed: "after-hello" }]);
});

test("a command for the user goes on a connection of its own, without a hello, and gets one response", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	const daemon = await FakeDaemon.listen(socket, () => "done");
	t.after(() => daemon.close());

	assert.equal(await userCommand(socket, { forget: "scout" }), "done");
	assert.deepEqual(daemon.lines, [{ command: { forget: "scout" } }]);
});

test("a command for the user fails at once while the daemon is down", async (t) => {
	const socket = tempSocket();
	t.after(() => fs.rmSync(path.dirname(socket), { recursive: true, force: true }));

	await assert.rejects(userCommand(socket, { forget: "scout" }), /dnd daemon isn't running/);
});
