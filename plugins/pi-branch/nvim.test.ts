import assert from "node:assert/strict";
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { after, before, test } from "node:test";
import { closeTerminal, locateTerminal, openTerminal } from "./nvim.ts";

const NAME = "doomed";
const FILE = "/sessions/doomed.jsonl";

let nvim: ChildProcess;
let tmp: string;

const expr = (e: string) =>
	execFileSync("nvim", ["--clean", "--headless", "--server", process.env.NVIM!, "--remote-expr", e], { encoding: "utf8" }).trim();

function alive(pid: number): boolean {
	try {
		process.kill(pid, 0);
		return true;
	} catch {
		return false;
	}
}

before(async () => {
	tmp = fs.mkdtempSync(path.join(os.tmpdir(), "pi-branch-nvim-"));
	process.env.NVIM = path.join(tmp, "nvim.sock");
	nvim = spawn("nvim", ["--clean", "--headless", "--listen", process.env.NVIM], { stdio: "ignore" });
	while (!fs.existsSync(process.env.NVIM)) await new Promise((r) => setTimeout(r, 50));
});

after(() => {
	nvim.kill();
	fs.rmSync(tmp, { recursive: true, force: true });
});

test("closing a branch wipes its terminal buffer and stops what runs in it", async () => {
	const { buf } = await openTerminal({ name: NAME, cmd: ["sleep", "60"], cwd: tmp, show: false });
	const pid = Number(expr(`jobpid(getbufvar(${buf}, '&channel'))`));

	await closeTerminal({ name: NAME, buf, file: FILE });

	await new Promise((r) => setTimeout(r, 300));
	assert.deepEqual({ exists: expr(`bufexists(${buf})`), alive: alive(pid) }, { exists: "0", alive: false });
});

test("a terminal that exits after its branch's folder is gone writes no exit file and raises no error", async () => {
	const branchDir = fs.mkdtempSync(path.join(tmp, "branch-"));
	const exitFile = path.join(branchDir, "exit.json");
	const { buf } = await openTerminal({ name: NAME, cmd: ["sleep", "60"], cwd: tmp, exitFile, show: false });
	fs.rmSync(branchDir, { recursive: true });

	await closeTerminal({ name: NAME, buf, file: FILE });

	await new Promise((r) => setTimeout(r, 300));
	assert.deepEqual({ exitFile: fs.existsSync(exitFile), errmsg: expr("v:errmsg") }, { exitFile: false, errmsg: "" });
});

test("closing a buffer that is already gone succeeds", async () => {
	const { buf } = await openTerminal({ name: NAME, cmd: ["sleep", "60"], cwd: tmp, show: false });
	await closeTerminal({ name: NAME, buf, file: FILE });

	await closeTerminal({ name: NAME, buf, file: FILE });
});

/** A terminal running `sleep`, as nvim recreates one when it restores a session. */
function plainTerminal(): number {
	return Number(expr(`luaeval('(function() local b = vim.api.nvim_create_buf(true, false) vim.api.nvim_buf_call(b, function() vim.fn.jobstart({ "sleep", "60" }, { term = true }) end) return b end)()')`));
}

test("closing a branch wipes the terminal its pi was restored into", async () => {
	const restored = plainTerminal();
	expr(`luaeval('(function() vim.b[${restored}].pi_session = { file = "${FILE}" } end)()')`);

	await closeTerminal({ name: NAME, buf: restored + 100, file: FILE });

	assert.equal(expr(`bufexists(${restored})`), "0");
});

test("closing a branch leaves another terminal that took its old buffer number alone", async () => {
	const other = plainTerminal();

	await closeTerminal({ name: NAME, buf: other, file: FILE });

	assert.equal(expr(`bufexists(${other})`), "1");
});

/** A terminal whose job, `sh`, runs `sleep` as its child; named as a restored pi's when given its session file. */
function piTerminal(file?: string): { buf: number; child: number } {
	const buf = Number(expr(`luaeval('(function() local b = vim.api.nvim_create_buf(true, false) vim.api.nvim_buf_call(b, function() vim.fn.jobstart({ "sh", "-c", "sleep 60; true" }, { term = true }) end) return b end)()')`));
	const job = Number(expr(`jobpid(getbufvar(${buf}, '&channel'))`));
	if (file) expr(`luaeval('(function() vim.api.nvim_buf_set_name(${buf}, "term://${tmp}//${job}:pi --session ${file}") end)()')`);
	let child = 0;
	while (!child) child = Number(execFileSync("sh", ["-c", `pgrep -P ${job} || true`], { encoding: "utf8" }).trim().split("\n")[0]);
	return { buf, child };
}

const tagOf = (buf: number) => expr(`getbufvar(${buf}, 'pi_branch')`);
const orcOf = (buf: number) => expr(`getbufvar(${buf}, 'pi_orc')`);

test("a started branch's terminal records its Orc", async () => {
	const { buf } = await openTerminal({ name: "started", cmd: ["sleep", "60"], cwd: tmp, show: false, orc: "/sessions/orc.jsonl" });

	assert.deepEqual({ tag: tagOf(buf), orc: orcOf(buf) }, { tag: "started", orc: "/sessions/orc.jsonl" });
});

test("locating an adopted branch finds the terminal its pi runs in and tags it", async () => {
	const other = piTerminal("/sessions/other.jsonl");
	const { buf, child } = piTerminal();

	const found = await locateTerminal({ name: "adopted", buf: other.buf, file: "/sessions/adopted.jsonl", pid: child, orc: "/sessions/orc.jsonl" });

	assert.deepEqual(
		{ found, tag: tagOf(buf), orc: orcOf(buf), other: tagOf(other.buf) },
		{ found: buf, tag: "adopted", orc: "/sessions/orc.jsonl", other: "" },
	);
});

test("locating a branch whose pi has stopped finds its terminal by the session file in its name", async () => {
	const { buf } = piTerminal("/sessions/stopped.jsonl");

	const found = await locateTerminal({ name: "stopped", buf: buf + 100, file: "/sessions/stopped.jsonl" });

	assert.deepEqual({ found, tag: tagOf(buf) }, { found: buf, tag: "stopped" });
});

test("locating a branch keeps its recorded terminal while that still carries its name", async () => {
	const { buf } = await openTerminal({ name: "kept", cmd: ["sleep", "60"], cwd: tmp, show: false });

	assert.equal(await locateTerminal({ name: "kept", buf, file: "/sessions/kept.jsonl" }), buf);
});

test("locating a branch with no terminal here finds none and tags nothing", async () => {
	const other = piTerminal("/sessions/unrelated.jsonl");

	const found = await locateTerminal({ name: "elsewhere", buf: other.buf, file: "/sessions/elsewhere.jsonl", pid: 1 });

	assert.deepEqual({ found, tag: tagOf(other.buf) }, { found: undefined, tag: "" });
});

test("closing a located adopted branch wipes its terminal and leaves the one at its stale buffer number alone", async () => {
	const stale = piTerminal("/sessions/stale-other.jsonl");
	const { buf, child } = piTerminal();
	const located = await locateTerminal({ name: "healed", buf: stale.buf, file: "/sessions/healed.jsonl", pid: child });

	await closeTerminal({ name: "healed", buf: located, file: "/sessions/healed.jsonl" });

	assert.deepEqual({ adopted: expr(`bufexists(${buf})`), stale: expr(`bufexists(${stale.buf})`) }, { adopted: "0", stale: "1" });
});
