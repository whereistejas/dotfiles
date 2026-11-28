import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { checkToolCall, type PolicyContext } from "./policy.ts";

const scratch = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "pi-branch-policy-")));
const own = path.join(scratch, "own");
const other = path.join(scratch, "other");
const plain = path.join(scratch, "plain");
for (const dir of [own, other]) execFileSync("jj", ["git", "init", dir], { stdio: "ignore" });
fs.mkdirSync(plain);

const ctx: PolicyContext = { cwd: own, writeRoots: [own], readOnlyTools: new Set() };

test("a worker writes inside its own jj repo", () => {
	assert.equal(checkToolCall("write", { path: path.join(own, "a.txt") }, ctx), undefined);
});

test("a worker writes inside another jj working copy, where jj can undo it too", () => {
	assert.equal(checkToolCall("edit", { path: path.join(other, "src", "lib.rs") }, ctx), undefined);
	assert.equal(checkToolCall("bash", { command: `cd ${other} && touch b.txt` }, ctx), undefined);
	assert.equal(checkToolCall("bash", { command: `echo x > ${path.join(other, "c.txt")}` }, ctx), undefined);
	assert.equal(checkToolCall("bash", { command: `cp a.txt ${other}/` }, ctx), undefined);
});

test("a write outside every jj working copy stays blocked", () => {
	assert.match(checkToolCall("write", { path: path.join(plain, "a.txt") }, ctx) ?? "", /outside/);
	assert.match(checkToolCall("bash", { command: `touch ${plain}/a.txt` }, ctx) ?? "", /outside/);
	assert.match(checkToolCall("bash", { command: `echo x > ${plain}/a.txt` }, ctx) ?? "", /outside/);
});

test("jj's own store is never writable", () => {
	assert.match(checkToolCall("write", { path: path.join(other, ".jj", "repo", "x") }, ctx) ?? "", /outside/);
	assert.match(checkToolCall("bash", { command: `rm -rf ${own}/.jj` }, ctx) ?? "", /outside/);
});

test.after(() => fs.rmSync(scratch, { recursive: true, force: true }));
