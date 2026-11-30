import assert from "node:assert/strict";
import fs from "node:fs";
import { registerHooks } from "node:module";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { fakeDnd, listed, supervised } from "./fake-dnd.ts";

registerHooks({
	resolve(specifier, context, next) {
		if (specifier === "@earendil-works/pi-tui") {
			return { url: "data:text/javascript,export const fuzzyFilter=(xs,q,key)=>xs.filter(x=>key(x).includes(q)); export const visibleWidth=s=>s.length;", shortCircuit: true };
		}
		return next(specifier, context);
	},
});
const { default: extension } = await import("./index.ts");

// No test may ask the user's own daemon.
process.env.DND_SOCKET = path.join(os.tmpdir(), "pi-mention-no-dnd", "dnd.sock");

function withEnv(t, env) {
	const previous = Object.fromEntries(Object.keys(env).map((key) => [key, process.env[key]]));
	const set = (vars) => {
		for (const [key, value] of Object.entries(vars)) if (value === undefined) delete process.env[key]; else process.env[key] = value;
	};
	set(env);
	t.after(() => set(previous));
}

for (const truncated of [false, true]) {
	test(`autocomplete bounds every subprocess and ${truncated ? "rejects truncated" : "parses complete"} records`, async () => {
		let start;
		let provider;
		const calls = [];
		const pi = {
			on: (name, handler) => { if (name === "session_start") start = handler; },
			async exec(command, args, options) {
				calls.push(options);
				const stdout = args[0] === "root" ? process.cwd() : args[0] === "bookmark" ? "topic\x1fabcdefgh\n" : args[0] === "log" ? "ijklmnop\x1f12345678\x1fChange\n" : "jj 1";
				return { code: 0, stdout, stderr: "", truncated: truncated && ["bookmark", "log"].includes(args[0]) };
			},
		};
		const current = { getSuggestions: async () => null, applyCompletion: () => {}, shouldTriggerFileCompletion: () => true };
		extension(pi);
		await start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => undefined }, ui: { addAutocompleteProvider: (factory) => { provider = factory(current); } } });
		for (let i = 0; i < 100 && calls.length < 3; i++) await new Promise(resolve => setTimeout(resolve, 1));
		await new Promise(resolve => setImmediate(resolve));
		const result = await provider.getSuggestions(["@"], 0, 1, { signal: new AbortController().signal });
		assert.ok(calls.length >= 3);
		assert.ok(calls.every(options => options.maxBuffer > 0 && options.maxBuffer <= 1024 * 1024));
		if (truncated) assert.equal(result, null);
		else assert.deepEqual(result.items.map(item => item.value), ["@topic", "@ijklmnop"]);
	});
}

test("session_start registers autocomplete without waiting on jj", async () => {
	let start;
	const commands = [];
	const pi = {
		on: (name, handler) => { if (name === "session_start") start = handler; },
		exec(command, args) {
			commands.push([command, ...args].join(" "));
			return new Promise(() => {});
		},
	};
	let providers = 0;
	extension(pi);
	const started = start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => undefined }, ui: { addAutocompleteProvider: () => { providers++; } } });
	const timeout = new Promise(resolve => setTimeout(() => resolve("timeout"), 50));

	assert.notEqual(await Promise.race([started, timeout]), "timeout");
	assert.equal(providers, 2, "the symbol and commit providers");
	assert.ok(!commands.includes("jj --version"));
});

test("@@<query> lists LSP symbols from the Neovims found by their own sockets and stays out of jj completion", async (t) => {
	const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-tmp-"));
	t.after(() => fs.rmSync(tmp, { recursive: true, force: true }));
	const socket = path.join(tmp, `nvim.${os.userInfo().username}`, "aBcDeF", `nvim.${process.pid}.0`);
	fs.mkdirSync(path.dirname(socket), { recursive: true });
	fs.writeFileSync(socket, "");
	withEnv(t, { TMPDIR: tmp, NVIM: undefined });

	let start;
	const providers = [];
	const servers = new Set();
	const pi = {
		on: (name, handler) => { if (name === "session_start") start = handler; },
		async exec(command, args) {
			if (command === "nvim") {
				servers.add(args[args.indexOf("--server") + 1]);
				const symbols = [{ name: "bar", kind: "Method", container: "Foo", file: `${process.cwd()}/src/a.rs`, line: 3, col: 5 }];
				return { code: 0, stdout: JSON.stringify({ done: true, clients: 1, symbols }), stderr: "", truncated: false };
			}
			return { code: 0, stdout: args[0] === "root" ? process.cwd() : "", stderr: "", truncated: false };
		},
	};
	const fallback = { getSuggestions: async () => ({ items: [{ value: "file", label: "file" }], prefix: "@" }), applyCompletion: () => {}, shouldTriggerFileCompletion: () => true };
	extension(pi);
	await start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => undefined }, ui: { addAutocompleteProvider: (factory) => { providers.push(factory); } } });
	const provider = providers.reduce((current, factory) => factory(current), fallback);

	const result = await provider.getSuggestions(["see @@bar"], 0, 9, { signal: new AbortController().signal });
	assert.equal(result.prefix, "@@bar");
	assert.deepEqual(result.items.map(item => item.value), ["src/a.rs:3:5 (Foo.bar)"]);
	assert.deepEqual([...servers], [socket]);
});

test("@ and @gg: list the live dnd actors but this session, marked free or supervised", async (t) => {
	const dnd = await fakeDnd(JSON.stringify({
		actors: [
			listed("goblin-75-loan-variants", { supervision: supervised }),
			listed("orc"),
			listed("scout-auth", { supervision: supervised, status: "starting" }),
			listed("goblin-80-lots", { supervision: supervised, status: { dead: { code: 1, tail: [] } } }),
			listed("other-orc", { status: "running" }),
		],
	}));
	t.after(dnd.close);
	withEnv(t, { DND_SOCKET: dnd.socket });

	let start;
	let provider;
	const pi = {
		on: (name, handler) => { if (name === "session_start") start = handler; },
		async exec(command, args) { return { code: args[0] === "--version" ? 0 : 1, stdout: "", stderr: "", truncated: false }; },
	};
	const current = { getSuggestions: async () => null, applyCompletion: () => ({ default: true }), shouldTriggerFileCompletion: () => true };
	extension(pi);
	await start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => "/sessions/orc.jsonl" }, ui: { addAutocompleteProvider: (factory) => { provider = factory(current); } } });
	const suggest = async (text) => (await provider.getSuggestions([text], 0, text.length, { signal: new AbortController().signal }))?.items ?? [];

	const all = await suggest("@gg:");
	assert.deepEqual(all.map(item => item.value), ["@goblin-75-loan-variants", "@other-orc", "@scout-auth"]);
	assert.match(all[0].label, /🔴 \/work\/goblin-75-loan-variants/);
	assert.match(all[1].label, /⚫ \/work\/other-orc/);
	assert.match(all[2].label, /🔴 \/work\/scout-auth/);
	assert.deepEqual((await suggest("@gg:75")).map(item => item.value), ["@goblin-75-loan-variants"]);
	assert.deepEqual((await suggest("@goblin-7")).map(item => item.value), ["@goblin-75-loan-variants"]);

	// An actor is inserted without a trailing space, so `@@<query>` can follow it.
	const applied = provider.applyCompletion(["see @gg:75"], 0, 10, all[0], "@gg:75");
	assert.deepEqual(applied, { lines: ["see @goblin-75-loan-variants"], cursorLine: 0, cursorCol: 28 });
	assert.deepEqual(provider.applyCompletion(["@x"], 0, 2, { value: "@xyz", label: "" }, "@x"), { default: true });
});

test("@gg: offers no actors when the dnd daemon isn't running, whatever ~/.pi/agent/branches holds", async (t) => {
	const home = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-home-"));
	t.after(() => fs.rmSync(home, { recursive: true, force: true }));
	withEnv(t, { HOME: home });
	const record = path.join(home, ".pi", "agent", "branches", "a");
	fs.mkdirSync(record, { recursive: true });
	fs.writeFileSync(path.join(record, "meta.json"), JSON.stringify({ id: "a", name: "scout", receiverFile: "/sessions/orc.jsonl", cwd: "/work/scout" }));

	let start;
	let provider;
	const pi = {
		on: (name, handler) => { if (name === "session_start") start = handler; },
		async exec(command, args) { return { code: args[0] === "--version" ? 0 : 1, stdout: "", stderr: "", truncated: false }; },
	};
	const current = { getSuggestions: async () => null, applyCompletion: () => ({ default: true }), shouldTriggerFileCompletion: () => true };
	extension(pi);
	await start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => "/sessions/orc.jsonl" }, ui: { addAutocompleteProvider: (factory) => { provider = factory(current); } } });

	assert.equal(await provider.getSuggestions(["@gg:"], 0, 4, { signal: new AbortController().signal }), null);
});

test("@<goblin>@@<query> looks symbols up in that goblin's workspace", async (t) => {
	const home = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-home-"));
	const workspace = path.join(home, "repo-goblin-75");
	fs.mkdirSync(workspace);
	const dnd = await fakeDnd(JSON.stringify({ actors: [listed("goblin-75-loan", { place: { owned: { dir: workspace, source: process.cwd() } }, supervision: supervised })] }));
	t.after(() => {
		dnd.close();
		fs.rmSync(home, { recursive: true, force: true });
	});
	withEnv(t, { NVIM: "test-socket", TMPDIR: home, DND_SOCKET: dnd.socket });

	let start;
	const providers = [];
	const pi = {
		on: (name, handler) => { if (name === "session_start") start = handler; },
		async exec(command, args) {
			if (command === "nvim") {
				const inGoblin = args.at(-1).includes(workspace);
				const symbols = [{ name: "bar", kind: "Method", container: "Foo", file: path.join(workspace, "src/a.rs"), line: 3, col: 5 }];
				return { code: 0, stdout: JSON.stringify({ done: true, clients: inGoblin ? 1 : 0, symbols: inGoblin ? symbols : [] }), stderr: "", truncated: false };
			}
			return { code: 0, stdout: args[0] === "root" ? process.cwd() : "", stderr: "", truncated: false };
		},
	};
	const fallback = { getSuggestions: async () => ({ items: [{ value: "file", label: "file" }], prefix: "@" }), applyCompletion: () => {}, shouldTriggerFileCompletion: () => true };
	extension(pi);
	await start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => "/sessions/orc.jsonl" }, ui: { addAutocompleteProvider: (factory) => { providers.push(factory); } } });
	const provider = providers.reduce((current, factory) => factory(current), fallback);
	const suggest = (text) => provider.getSuggestions([text], 0, text.length, { signal: new AbortController().signal });

	const result = await suggest("see @goblin-75-loan@@bar");
	assert.equal(result.prefix, "@goblin-75-loan@@bar");
	assert.deepEqual(result.items.map(item => item.value), [`${path.relative(process.cwd(), workspace)}/src/a.rs:3:5 (Foo.bar)`]);
	assert.equal(await suggest("see @nobody@@bar"), null);
});
