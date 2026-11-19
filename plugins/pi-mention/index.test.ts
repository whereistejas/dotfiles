import assert from "node:assert/strict";
import fs from "node:fs";
import { registerHooks } from "node:module";
import os from "node:os";
import path from "node:path";
import test from "node:test";

registerHooks({
	resolve(specifier, context, next) {
		if (specifier === "@earendil-works/pi-tui") {
			return { url: "data:text/javascript,export const fuzzyFilter=(xs,q,key)=>xs.filter(x=>key(x).includes(q)); export const visibleWidth=s=>s.length;", shortCircuit: true };
		}
		return next(specifier, context);
	},
});
const { default: extension } = await import("./index.ts");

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
		await new Promise(resolve => setImmediate(resolve));
		const result = await provider.getSuggestions(["@"], 0, 1, { signal: new AbortController().signal });
		assert.ok(calls.length >= 4);
		assert.ok(calls.every(options => options.maxBuffer > 0 && options.maxBuffer <= 1024 * 1024));
		if (truncated) assert.equal(result, null);
		else assert.deepEqual(result.items.map(item => item.value), ["@topic", "@ijklmnop"]);
	});
}

test("@@<query> lists LSP symbols from Neovim and stays out of jj completion", async (t) => {
	const previous = process.env.NVIM;
	process.env.NVIM = "test-socket";
	t.after(() => { if (previous === undefined) delete process.env.NVIM; else process.env.NVIM = previous; });

	let start;
	const providers = [];
	const pi = {
		on: (name, handler) => { if (name === "session_start") start = handler; },
		async exec(command, args) {
			if (command === "nvim") {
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
});

test("@ and @gg: list this session's goblins with their MR and state", async (t) => {
	const previous = process.env.HOME;
	process.env.HOME = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-home-"));
	t.after(() => { fs.rmSync(process.env.HOME, { recursive: true, force: true }); process.env.HOME = previous; });
	const branches = path.join(process.env.HOME, ".pi", "agent", "branches");
	const goblin = (id, name, receiverFile, files = {}) => {
		fs.mkdirSync(path.join(branches, id), { recursive: true });
		fs.writeFileSync(path.join(branches, id, "meta.json"), JSON.stringify({ id, name, receiverFile, cwd: `/work/${name}` }));
		for (const [file, data] of Object.entries(files)) fs.writeFileSync(path.join(branches, id, file), JSON.stringify(data));
	};
	goblin("a", "goblin-75-loan-variants", "orc.jsonl", { "status.json": { state: "idle" } });
	goblin("b", "scout-auth", "orc.jsonl");
	goblin("c", "goblin-80-lots", "orc.jsonl", { "status.json": { state: "running" }, "exit.json": { code: 1 } });
	goblin("d", "goblin-90-elsewhere", "other-orc.jsonl");

	let start;
	let provider;
	const pi = {
		on: (name, handler) => { if (name === "session_start") start = handler; },
		async exec(command, args) { return { code: args[0] === "--version" ? 0 : 1, stdout: "", stderr: "", truncated: false }; },
	};
	const current = { getSuggestions: async () => null, applyCompletion: () => ({ default: true }), shouldTriggerFileCompletion: () => true };
	extension(pi);
	await start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => "orc.jsonl" }, ui: { addAutocompleteProvider: (factory) => { provider = factory(current); } } });
	const suggest = async (text) => (await provider.getSuggestions([text], 0, text.length, { signal: new AbortController().signal }))?.items ?? [];

	const all = await suggest("@gg:");
	assert.deepEqual(all.map(item => item.value), ["@goblin-75-loan-variants", "@goblin-80-lots", "@scout-auth"]);
	assert.match(all[0].label, /goblin !75 · idle · \/work\/goblin-75-loan-variants/);
	assert.match(all[1].label, /goblin !80 · exited/);
	assert.match(all[2].label, /goblin · starting/);
	assert.deepEqual((await suggest("@gg:80")).map(item => item.value), ["@goblin-80-lots"]);
	assert.deepEqual((await suggest("@goblin-7")).map(item => item.value), ["@goblin-75-loan-variants"]);

	// A goblin is inserted without a trailing space, so `@@<query>` can follow it.
	const applied = provider.applyCompletion(["see @gg:75"], 0, 10, all[0], "@gg:75");
	assert.deepEqual(applied, { lines: ["see @goblin-75-loan-variants"], cursorLine: 0, cursorCol: 28 });
	assert.deepEqual(provider.applyCompletion(["@x"], 0, 2, { value: "@xyz", label: "" }, "@x"), { default: true });
});

test("@<goblin>@@<query> looks symbols up in that goblin's workspace", async (t) => {
	const previous = { HOME: process.env.HOME, NVIM: process.env.NVIM };
	process.env.HOME = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-home-"));
	process.env.NVIM = "test-socket";
	t.after(() => {
		fs.rmSync(process.env.HOME, { recursive: true, force: true });
		for (const [key, value] of Object.entries(previous)) if (value === undefined) delete process.env[key]; else process.env[key] = value;
	});
	const workspace = path.join(process.env.HOME, "repo-goblin-75");
	fs.mkdirSync(workspace);
	const record = path.join(process.env.HOME, ".pi", "agent", "branches", "a");
	fs.mkdirSync(record, { recursive: true });
	fs.writeFileSync(path.join(record, "meta.json"), JSON.stringify({ id: "a", name: "goblin-75-loan", receiverFile: "orc.jsonl", cwd: workspace, workspace }));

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
	await start({}, { mode: "tui", cwd: process.cwd(), sessionManager: { getSessionFile: () => "orc.jsonl" }, ui: { addAutocompleteProvider: (factory) => { providers.push(factory); } } });
	const provider = providers.reduce((current, factory) => factory(current), fallback);
	const suggest = (text) => provider.getSuggestions([text], 0, text.length, { signal: new AbortController().signal });

	const result = await suggest("see @goblin-75-loan@@bar");
	assert.equal(result.prefix, "@goblin-75-loan@@bar");
	assert.deepEqual(result.items.map(item => item.value), [`${path.relative(process.cwd(), workspace)}/src/a.rs:3:5 (Foo.bar)`]);
	assert.equal(await suggest("see @nobody@@bar"), null);
});
