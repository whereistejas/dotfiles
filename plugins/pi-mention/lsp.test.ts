import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { createCache, extractSymbolQuery, nvimRunDir, nvimServers, querySymbols, sessionSymbols, symbolRow } from "./lsp.ts";

const symbol = { name: "bar", kind: "Method", container: "Foo", file: "/repo/src/a.rs", line: 3, col: 5 };

test("extractSymbolQuery matches [@<goblin>]@@<query> at a word boundary only", () => {
	assert.deepEqual(extractSymbolQuery("see @@Foo"), { query: "Foo" });
	assert.deepEqual(extractSymbolQuery("@@"), { query: "" });
	assert.deepEqual(extractSymbolQuery("see @goblin-75-loan@@Foo"), { scope: "goblin-75-loan", query: "Foo" });
	assert.equal(extractSymbolQuery("a@@Foo"), undefined);
	assert.equal(extractSymbolQuery("a@goblin@@Foo"), undefined);
	assert.equal(extractSymbolQuery("@Foo"), undefined);
	assert.equal(extractSymbolQuery("@@Foo bar"), undefined);
});

test("symbolRow inserts a cwd-relative path:line:col with the qualified name", () => {
	assert.deepEqual(symbolRow(symbol, "/repo"), {
		tag: "Foo.bar",
		detail: "method src/a.rs:3",
		value: "src/a.rs:3:5 (Foo.bar)",
	});
	assert.equal(symbolRow({ ...symbol, file: "/other/b.rs", container: undefined }, "/repo").value, "../other/b.rs:3:5 (bar)");
	assert.equal(symbolRow({ ...symbol, line: undefined, col: undefined }, "/repo").value, "src/a.rs (Foo.bar)");
});

test("querySymbols polls Neovim until the request is done and drops duplicates", async () => {
	const replies = [{ done: false }, { done: false }, { done: true, clients: 1, symbols: [symbol, symbol] }];
	const requests = [];
	const call = async (fn, args) => {
		requests.push([fn, args]);
		return replies.shift();
	};
	const result = await querySymbols(call, { id: "1", cwd: "/repo", query: "bar" }, new AbortController().signal);
	assert.deepEqual(result, [symbol]);
	assert.equal(requests.length, 3);
	assert.ok(requests.every(([fn, args]) => fn === "symbols" && args.id === "1"));
});

test("querySymbols treats a non-array symbol list as empty", async () => {
	const call = async () => ({ done: true, clients: 1, symbols: {} });
	assert.deepEqual(await querySymbols(call, { id: "1", cwd: "/repo", query: "x" }, new AbortController().signal), []);
});

test("querySymbols answers nothing when Neovim has no client for the cwd", async () => {
	const call = async () => ({ done: true, clients: 0, symbols: [] });
	assert.equal(await querySymbols(call, { id: "1", cwd: "/repo", query: "x" }, new AbortController().signal), undefined);
});

test("sessionSymbols merges the sessions that answer, and answers nothing when none does", async () => {
	const other = { ...symbol, name: "baz" };
	const reply = { a: { done: true, clients: 1, symbols: [symbol] }, b: { done: true, clients: 0, symbols: [] }, c: undefined, d: { done: true, clients: 2, symbols: [other, symbol] } };
	const call = (server) => async () => reply[server];
	const request = { id: "1", cwd: "/repo", query: "ba" };
	const signal = new AbortController().signal;
	assert.deepEqual(await sessionSymbols(["a", "b", "c", "d"].map(call), request, signal), [symbol, other]);
	assert.equal(await sessionSymbols(["b", "c"].map(call), request, signal), undefined);
});

test("nvimServers finds each running Neovim by the socket it started on its own, $NVIM first", (t) => {
	const run = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-run-"));
	t.after(() => fs.rmSync(run, { recursive: true, force: true }));
	const socket = (dir, file) => {
		fs.mkdirSync(path.join(run, dir), { recursive: true });
		fs.writeFileSync(path.join(run, dir, file), "");
		return path.join(run, dir, file);
	};
	const first = socket("a1B2c3", "nvim.100.0");
	const second = socket("d4E5f6", "nvim.200.0");
	socket("g7H8i9", "nvim.300.0");
	socket("jKlMnO", "nvim.200.1");
	socket("pQrStU", "notes.txt");
	socket("servery", "dotfi-1.pipe");
	const alive = (pid) => pid !== 300;

	assert.deepEqual(nvimServers(undefined, run, alive), [first, second]);
	assert.deepEqual(nvimServers(second, run, alive), [second, first]);
	assert.deepEqual(nvimServers("/elsewhere/listen.sock", run, alive), ["/elsewhere/listen.sock", first, second]);
	assert.deepEqual(nvimServers("/elsewhere/listen.sock", path.join(run, "missing"), alive), ["/elsewhere/listen.sock"]);
	assert.deepEqual(nvimServers(undefined, path.join(run, "missing"), alive), []);
});

test("nvimServers finds a real Neovim by its v:servername", async (t) => {
	try {
		execFileSync("nvim", ["--version"], { stdio: "ignore" });
	} catch {
		t.skip("no nvim on PATH");
		return;
	}
	const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-nvim-"));
	const out = path.join(dir, "servername");
	const nvim = spawn("nvim", ["--clean", "--headless", "-c", `call writefile([v:servername], '${out}')`], { stdio: "ignore" });
	t.after(() => {
		nvim.kill();
		fs.rmSync(dir, { recursive: true, force: true });
	});

	const deadline = Date.now() + 5_000;
	while (!fs.existsSync(out) && Date.now() < deadline) await new Promise((resolve) => setTimeout(resolve, 20));
	const servername = fs.readFileSync(out, "utf8").trim();
	assert.equal(path.dirname(path.dirname(servername)), nvimRunDir());
	assert.ok(nvimServers(undefined).includes(servername));
});

test("querySymbols gives up once aborted or when Neovim fails", async () => {
	const controller = new AbortController();
	const call = async () => {
		controller.abort();
		return { done: false };
	};
	assert.equal(await querySymbols(call, { id: "1", cwd: "/repo", query: "x" }, controller.signal), undefined);
	assert.equal(await querySymbols(async () => undefined, { id: "2", cwd: "/repo", query: "x" }, new AbortController().signal), undefined);
});

test("the cache shares a fetch in flight", async () => {
	let fetches = 0;
	const get = createCache(async () => {
		fetches++;
		await new Promise((resolve) => setImmediate(resolve));
		return [symbol];
	}, 60_000);
	const signal = new AbortController().signal;
	assert.deepEqual(await Promise.all([get("bar", signal), get("bar", signal)]), [[symbol], [symbol]]);
	assert.equal(fetches, 1);
});

test("the cache serves fresh hits and never caches failures", async () => {
	const answers = [undefined, [symbol]];
	let fetches = 0;
	const get = createCache(async () => {
		fetches++;
		return answers.shift();
	}, 60_000);
	const signal = new AbortController().signal;
	assert.equal(await get("bar", signal), undefined);
	assert.deepEqual(await get("bar", signal), [symbol]);
	assert.deepEqual(await get("bar", signal), [symbol]);
	assert.equal(fetches, 2);
});
