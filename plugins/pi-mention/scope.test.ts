import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { createWorkspaceSymbols, parseTags } from "./scope.ts";

const tag = (name, file, line, extra = {}) => JSON.stringify({ _type: "tag", name, path: file, line, kind: "function", ...extra });

test("parseTags reads ctags JSON lines into symbols under the folder ctags ran in", () => {
	const stdout = [
		tag("new_fn", "src/a.rs", 3, { scope: "Foo", scopeKind: "implementation" }),
		JSON.stringify({ _type: "ptag", name: "TAG_PROGRAM_NAME" }),
		"not json",
		"",
	].join("\n");
	assert.deepEqual(parseTags(stdout, "/ws"), [{ name: "new_fn", kind: "function", container: "Foo", file: "/ws/src/a.rs", line: 3 }]);
});

function setup(t, { own, main = () => undefined, stale = false }) {
	const root = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-scope-"));
	t.after(() => fs.rmSync(root, { recursive: true, force: true }));
	const orc = path.join(root, "repo");
	const goblin = path.join(root, "repo-goblin");
	for (const dir of [orc, goblin]) fs.mkdirSync(path.join(dir, "src"), { recursive: true });
	const files = { orc: { "src/a.rs": "old", "src/b.rs": "same", "src/c.rs": "old" }, goblin: { "src/a.rs": "new", "src/b.rs": "same", "src/c.rs": "new" } };
	for (const [dir, contents] of [[orc, files.orc], [goblin, files.goblin]]) {
		for (const [file, content] of Object.entries(contents)) fs.writeFileSync(path.join(dir, file), content);
	}

	const calls = [];
	const exec = async (command, args, cwd) => {
		calls.push([command, args, cwd]);
		if (stale && cwd === goblin && command === "jj" && !args.includes("--ignore-working-copy")) return undefined;
		args = args.filter((arg) => arg !== "--ignore-working-copy");
		if (command === "jj" && args[0] === "root") return `${orc}\n`;
		if (command === "jj" && args[0] === "log") return "c0ffee";
		if (command === "jj" && args[0] === "diff") return args.includes("c0ffee") ? "src/a.rs\nsrc/gone.rs\n" : undefined;
		if (command === "jj" && args[0] === "file") return "src/a.rs\nsrc/b.rs\n";
		if (command === "ctags") {
			const files = args.filter((arg) => arg.startsWith("src/"));
			return files.map((file) => tag(`${path.basename(file, ".rs")}_fn`, file, 7)).join("\n");
		}
		return undefined;
	};
	const lsp = async (dir, query) => {
		const symbols = dir === goblin ? own : dir === orc ? main(orc) : undefined;
		return symbols?.filter((s) => s.name.includes(query));
	};
	return { orc, goblin, calls, lookup: createWorkspaceSymbols(exec, lsp, orc, 60_000) };
}

const signal = new AbortController().signal;

test("a client rooted in the goblin's workspace answers on its own", async (t) => {
	const own = [{ name: "a_fn", kind: "Function", file: "/x/src/a.rs", line: 1 }];
	const { goblin, calls, lookup } = setup(t, { own, main: () => [] });
	assert.deepEqual(await lookup(goblin, "a_", signal), own);
	assert.deepEqual(calls, []);
});

test("without one, the main checkout's client answers for files the goblin left alone, ctags for the rest", async (t) => {
	// jj's diff misses src/c.rs, as it does in a stale working copy, but its bytes differ on disk.
	const main = (orc) => [
		{ name: "b_fn", kind: "Function", file: path.join(orc, "src/b.rs"), line: 2, col: 4 },
		{ name: "a_old_fn", kind: "Function", file: path.join(orc, "src/a.rs"), line: 9 },
		{ name: "c_old_fn", kind: "Function", file: path.join(orc, "src/c.rs"), line: 9 },
		{ name: "elsewhere_fn", kind: "Function", file: "/rust/lib.rs", line: 1 },
	];
	const { goblin, calls, lookup } = setup(t, { own: undefined, main });
	assert.deepEqual(await lookup(goblin, "_fn", signal), [
		{ name: "a_fn", kind: "function", file: path.join(goblin, "src/a.rs"), line: 7 },
		{ name: "b_fn", kind: "Function", file: path.join(goblin, "src/b.rs"), line: 2, col: 4 },
	]);
	// ctags only reads the changed files that still exist, in the goblin's workspace.
	const ctags = calls.filter(([command]) => command === "ctags");
	assert.deepEqual(ctags.map(([, args, cwd]) => [args.filter((arg) => arg.startsWith("src/")), cwd]), [[["src/a.rs"], goblin]]);
});

test("a stale goblin working copy is read as last recorded instead of snapshotted", async (t) => {
	const main = (orc) => [{ name: "b_fn", kind: "Function", file: path.join(orc, "src/b.rs"), line: 2 }];
	const { goblin, lookup } = setup(t, { own: undefined, main, stale: true });
	assert.deepEqual((await lookup(goblin, "_fn", signal)).map((s) => [s.name, s.file]), [["a_fn", path.join(goblin, "src/a.rs")], ["b_fn", path.join(goblin, "src/b.rs")]]);
	const { goblin: other, lookup: whole } = setup(t, { own: undefined, stale: true });
	assert.deepEqual((await whole(other, "fn", signal)).map((s) => s.name), ["a_fn", "b_fn"]);
});

test("with no client at all, ctags covers the goblin's whole workspace, once per TTL", async (t) => {
	const { goblin, calls, lookup } = setup(t, { own: undefined });
	assert.deepEqual((await lookup(goblin, "fn", signal)).map((s) => s.name), ["a_fn", "b_fn"]);
	assert.deepEqual((await lookup(goblin, "b_", signal)).map((s) => s.name), ["b_fn"]);
	assert.equal(calls.filter(([command]) => command === "ctags").length, 1);
});

test("unscoped, a cwd without a client falls back to ctags without diffing it against itself", async (t) => {
	const { orc, calls, lookup } = setup(t, { own: undefined });
	assert.deepEqual((await lookup(orc, "a_", signal)).map((s) => s.name), ["a_fn"]);
	assert.ok(!calls.some(([command, args]) => command === "jj" && args[0] === "diff"));
});
