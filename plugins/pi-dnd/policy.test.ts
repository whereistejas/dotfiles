import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import { blockReason, checkToolCall, forcedGitPush, forcedJjPush, golemTools, type PolicyContext, type Runner } from "./policy.ts";
import type { Caps, Supervision } from "./wire.ts";

const scratch = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "pi-dnd-policy-")));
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

const ORC = "01a20d51-6ee6-715e-835b-c0883aedcaee";
const NONE: Caps = { force_push: false, subagents: false, tools: "all" };
const under = (caps: Partial<Caps> = {}): Supervision => ({ supervised: { parent: ORC, caps: { ...NONE, ...caps } } });

const FORWARD = "Changes to push to origin:\n  bookmark: b [move forward from caccebc553f7 to 1acfe2ef2256]\nDry-run requested, not pushing.\n";
const SIDEWAYS = "Changes to push to origin:\n  bookmark: b [move sideways from 49f78deebc4c to cb7a5c9393cf]\nDry-run requested, not pushing.\n";

/** A runner that answers every dry run with `output` and records where it ran. */
function dryRuns(output = FORWARD) {
	const calls: [string, string[], string][] = [];
	const run: Runner = async (program, args, cwd) => {
		calls.push([program, args, cwd]);
		return { code: 0, output };
	};
	return { calls, run };
}

test("a free actor runs under no policy", async () => {
	const { calls, run } = dryRuns(SIDEWAYS);
	assert.equal(await blockReason("free", "write", { path: path.join(plain, "a.txt") }, ctx, run), undefined);
	assert.equal(await blockReason("free", "bash", { command: "jj git push" }, ctx, run), undefined);
	assert.deepEqual(calls, []);
});

test("a goblin works under the base policy", async () => {
	const { run } = dryRuns();
	assert.match((await blockReason(under(), "write", { path: path.join(plain, "a.txt") }, ctx, run)) ?? "", /outside/);
	assert.equal(await blockReason(under(), "write", { path: path.join(own, "a.txt") }, ctx, run), undefined);
	assert.match((await blockReason(under(), "bash", { command: "ssh host" }, ctx, run)) ?? "", /outside this machine/);
});

test("a goblin calls only the tools its caps allow", async () => {
	const { run } = dryRuns();
	const readOnly = under({ tools: { only: ["read"] } });
	assert.equal(await blockReason(readOnly, "read", { path: "a.txt" }, ctx, run), undefined);
	assert.match((await blockReason(readOnly, "bash", { command: "ls" }, ctx, run)) ?? "", /bash/);
});

test("a goblin spawns and adopts only with the subagents cap, and uses the rest of dnd without it", async () => {
	const { run } = dryRuns();
	const cases: [string, Supervision, string, boolean][] = [
		["spawn without the cap", under(), "spawn", true],
		["adopt without the cap", under(), "adopt", true],
		["send without the cap", under(), "send", false],
		["list without the cap", under(), "list", false],
		["spawn with the cap", under({ subagents: true }), "spawn", false],
	];

	for (const [name, supervision, action, blocked] of cases) {
		const reason = await blockReason(supervision, "dnd", { action }, ctx, run);
		assert.deepEqual([name, reason !== undefined], [name, blocked]);
	}
});

test("a goblin pushes and writes MRs, and force-pushes only with the cap", async () => {
	const cases: [string, Supervision, string, string, boolean][] = [
		["git push", under(), "git push origin b", FORWARD, false],
		["git push --force", under(), "git push --force origin b", FORWARD, true],
		["git push --force with the cap", under({ force_push: true }), "git push --force origin b", FORWARD, false],
		["jj forward push", under(), "jj git push -b b", FORWARD, false],
		["jj sideways push", under(), "jj git push -b b", SIDEWAYS, true],
		["jj sideways push with the cap", under({ force_push: true }), "jj git push -b b", SIDEWAYS, false],
		["MR write", under(), "glab mr create --fill", FORWARD, false],
	];

	for (const [name, supervision, command, output, blocked] of cases) {
		const reason = await blockReason(supervision, "bash", { command }, ctx, dryRuns(output).run);
		assert.deepEqual([name, reason !== undefined], [name, blocked]);
	}
});

test("each jj push is dry-run in the folder its cds lead to", async () => {
	const { calls, run } = dryRuns();
	await blockReason(under(), "bash", { command: `cd ${other} && jj git push -b b; cd ${own} && jj --no-pager git push --all` }, ctx, run);
	assert.deepEqual(calls, [
		["jj", ["git", "push", "-b", "b", "--dry-run"], other],
		["jj", ["--no-pager", "git", "push", "--all", "--dry-run"], own],
	]);
});

test("a jj push whose dry run fails is blocked, naming why", async () => {
	const failing: Runner = async () => {
		throw new Error("timed out");
	};
	assert.match((await blockReason(under(), "bash", { command: "jj git push" }, ctx, failing)) ?? "", /timed out/);
});

test("a git push is forced when it can overwrite or delete what the remote has", () => {
	const cases: [string, boolean][] = [
		["push origin b", false],
		["push -u origin b", false],
		["push -f origin b", true],
		["push -uf origin b", true],
		["push --force origin b", true],
		["push --force-with-lease origin b", true],
		["push --force-if-includes origin b", true],
		["push --mirror origin", true],
		["push --delete origin b", true],
		["push -d origin b", true],
		["push --prune origin", true],
		["push origin +b", true],
		["push origin :b", true],
	];

	for (const [command, forced] of cases) {
		assert.deepEqual([command, forcedGitPush(command.split(" ")) !== undefined], [command, forced]);
	}
});

test("a jj dry run is forced when it moves a bookmark sideways or backwards, deletes one, or can't be read", () => {
	const cases: [string, number, string, boolean][] = [
		["forward", 0, FORWARD, false],
		["new bookmark", 0, "Changes to push to origin:\n  bookmark: n [add to 275eaa0b8d73]\nDry-run requested, not pushing.\n", false],
		["nothing to push", 0, "Bookmark b@origin already matches b\nNothing changed.\n", false],
		["no such bookmark", 0, "Warning: No matching bookmarks for names: nope\nNothing changed.\n", false],
		["sideways", 0, SIDEWAYS, true],
		["backward", 0, "Changes to push to origin:\n  bookmark: b [move backward from 275eaa0b8d73 to c305cf6a0bd1]\nDry-run requested, not pushing.\n", true],
		["delete", 0, "Changes to push to origin:\n  bookmark: t [delete from 275eaa0b8d73]\nDry-run requested, not pushing.\n", true],
		["error", 1, "Error: There is no jj repo in \".\"\n", true],
		["unknown output", 0, "Changes to push to origin:\n  bookmark: b [teleport to 275eaa0b8d73]\n", true],
	];

	for (const [name, code, output, forced] of cases) {
		assert.deepEqual([name, forcedJjPush({ code, output }) !== undefined], [name, forced]);
	}
});

test.after(() => fs.rmSync(scratch, { recursive: true, force: true }));

const GOLEM: Supervision = {
	golem: { maker: ORC, model: "anthropic/claude-haiku-5-5", prompt: "check", timeout: "30s", every: "5m", until: { secs_since_epoch: 7200, nanos_since_epoch: 0 }, next: { secs_since_epoch: 300, nanos_since_epoch: 0 } },
};

test("a golem calls only read-only tools, bash held to read-only commands, and of dnd only peek and list", async () => {
	const readOnly = { ...ctx, readOnlyTools: new Set(["mcp__docs__search"]) };
	const cases: [string, Record<string, unknown>, boolean][] = [
		["read", { path: "a.txt" }, false],
		["ffgrep", { pattern: "x" }, false],
		["mcp__docs__search", {}, false],
		["dnd", { action: "peek", target: "scout" }, false],
		["dnd", { action: "list" }, false],
		["dnd", { action: "send", target: "scout", message: "hi" }, true],
		["dnd", { action: "golem", name: "g", task: "t" }, true],
		["dnd", { action: "spawn", name: "g", task: "t" }, true],
		["dnd", {}, true],
		["bash", { command: "ls" }, false],
		["bash", { command: "touch a.txt" }, true],
		["write", { path: path.join(own, "a.txt") }, true],
		["edit", { path: path.join(own, "a.txt") }, true],
		["codemode", { script: "1" }, true],
		["mcp__docs__delete", {}, true],
	];

	for (const [tool, input, blocked] of cases) {
		const reason = await blockReason(GOLEM, tool, input, readOnly, dryRuns().run);
		assert.deepEqual([tool, input, reason !== undefined], [tool, input, blocked]);
	}
	assert.match((await blockReason(GOLEM, "codemode", { script: "1" }, readOnly, dryRuns().run)) ?? "", /codemode isn't read-only/);
	assert.match((await blockReason(GOLEM, "dnd", { action: "send" }, readOnly, dryRuns().run)) ?? "", /dnd send/);
});

test("a golem runs the commands that watch CI, MRs, remotes and files", async () => {
	const commands = [
		`glab mr view 127 -F json | jq '.head_pipeline | {status, web_url}'`,
		"glab ci status --branch main 2>&1",
		"glab api projects/1/pipelines/2/jobs --paginate",
		"gh pr checks 12 && gh run list --limit 5",
		"gh api repos/o/r/actions/runs",
		"jj git fetch && jj log -r 'main@origin' --no-graph -T 'commit_id.short()'",
		"jj op log --limit 3; jj bookmark list --all",
		"git fetch origin && git log --oneline origin/main -5",
		"curl -sSL https://example.com/status | jq -r .state",
		"rg -n TODO src 2>/dev/null | head -20",
		"cat Cargo.toml | wc -l",
		"find . -name '*.rs' -newer Cargo.lock | sort | uniq -c",
		"timeout 10 kubectl get pods -n web",
		"sleep 5; date",
		"bash -c 'jj st'",
		"(cd sub && git status) || echo missing",
		`grep -c "error|panic" log.txt`,
		"jq '.[] | select(.n > 1)' pipelines.json",
		"glab auth status",
		"jira-cli read REC-1",
	];

	for (const command of commands) {
		assert.deepEqual([command, await blockReason(GOLEM, "bash", { command }, ctx, dryRuns().run)], [command, undefined]);
	}
});

test("a golem runs no command that writes, reaches out to change something, or that it can't vet", async () => {
	const commands = [
		"glab mr merge 127",
		"gh pr comment 12 -b hi",
		"glab api -X POST projects/1/pipeline",
		"jj new",
		"jj describe -m x",
		"jj git push",
		"jj --config ui.diff-formatter=evil diff",
		"git commit -m x",
		"git push",
		"git -c core.fsmonitor=evil status",
		"git log --output=log.txt",
		"git branch topic",
		"git reflog expire --all",
		"gh auth token",
		`echo x > "a file.txt"`,
		"curl -X POST https://example.com",
		"curl -d x=1 https://example.com",
		"curl -sSLo out.json https://example.com",
		"curl -s https://example.com > out.json",
		"echo x > a.txt",
		"echo x >> a.txt",
		"cat a.txt | tee b.txt",
		"rm -rf target",
		"mkdir d",
		"find . -delete",
		"find . -exec rm {} ;",
		"fd -x rm",
		"sort -o out.txt a.txt",
		"uniq a.txt b.txt",
		"rg --pre evil x",
		"sed -i s/a/b/ a.txt",
		"python3 -c 'print(1)'",
		"bash script.sh",
		"./jq .",
		"cargo build",
		"ls | xargs rm",
		"$CMD",
		"echo $(rm a.txt)",
		"echo `rm a.txt`",
		`echo "$(rm a.txt)"`,
		"GIT_EXTERNAL_DIFF=evil git diff",
		"env PAGER=evil jj log",
	];

	for (const command of commands) {
		assert.deepEqual([command, (await blockReason(GOLEM, "bash", { command }, ctx, dryRuns().run)) !== undefined], [command, true]);
	}
});

test("a golem is left with the tools pi marks read-only, pi's own read tools, bash and dnd", () => {
	const all = [
		{ name: "read" },
		{ name: "bash" },
		{ name: "write" },
		{ name: "dnd" },
		{ name: "codemode" },
		{ name: "ffgrep" },
		{ name: "mcp__docs__search", annotations: { readOnlyHint: true } },
		{ name: "mcp__docs__delete", annotations: { destructiveHint: true } },
		{ name: "mcp__docs__peek", annotations: { readOnlyHint: false } },
	];

	assert.deepEqual(golemTools(all), ["read", "bash", "ffgrep", "mcp__docs__search", "dnd"]);
});
