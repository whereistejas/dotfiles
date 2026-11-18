import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { root } from "./test-hooks.ts";

const { adopt, locateSession, reopen, workspaceUsers } = await import("./resume.ts");
const { adoptFile, branchDir, inbox, loadMeta, post, readJson, saveMeta, statusFile, takeName } = await import("./store.ts");

const sessions = path.join(root, "sessions-store");

function session(file: string, id: string, cwd = root): string {
	const full = path.join(sessions, file);
	fs.mkdirSync(path.dirname(full), { recursive: true });
	fs.writeFileSync(full, `${JSON.stringify({ type: "session", version: 3, id, timestamp: "now", cwd })}\n`);
	return full;
}

const meta = (id: string, workerFile: string, extra = {}) => ({
	id, name: "owner-mr7", flow: "tool", cwd: "/repo-owner-mr7", workspace: "/repo-owner-mr7", workerFile, receiverFile: "old-orc.jsonl", createdAt: "then", ...extra,
});

test("a session is found by its file, or by its id in a parent's forks", () => {
	const top = session("--repo--/2026_top-id.jsonl", "top-id");
	const fork = session("--repo--/2026_old-orc/forks/fresh-abcd.jsonl", "goblin-id");

	assert.deepEqual(locateSession(top, sessions, "/"), { file: top, id: "top-id", cwd: root });
	assert.deepEqual(locateSession("goblin-id", sessions, "/"), { file: fork, id: "goblin-id", cwd: root });
	assert.throws(() => locateSession("missing-id", sessions, "/"), /no session/);
	assert.throws(() => locateSession(path.join(sessions, "nope.jsonl"), sessions, "/"), /no session/);
});

test("adopting a goblin of a dead Orc takes over its undelivered reports but not its workspace", () => {
	const file = session("--repo--/2026_dead-orc/forks/fresh-efgh.jsonl", "goblin-2", "/repo-owner-mr7");
	saveMeta(meta("old-branch", file, { remote: true, subagents: true }));
	post("old-branch", "to-receiver", { id: "pending-report", text: "Pushed !7" });

	const adopted = reopen({ file, id: "goblin-2", cwd: "/repo-owner-mr7" }, "orc.jsonl", { name: "owner-mr7" });

	assert.deepEqual(
		{ ...adopted, id: undefined, createdAt: undefined },
		{ id: undefined, createdAt: undefined, name: "owner-mr7", flow: "tool", cwd: "/repo-owner-mr7", workerFile: file, receiverFile: "orc.jsonl", model: undefined, remote: true, subagents: true, resumed: true },
	);
	assert.deepEqual(loadMeta(adopted.id), JSON.parse(JSON.stringify(adopted)));
	assert.equal(fs.existsSync(branchDir("old-branch")), false);
	assert.deepEqual(inbox(adopted.id, "to-receiver").map(({ message }) => message.text), ["Pushed !7"]);
	assert.equal(readJson(statusFile(adopted.id)).state, "idle");
});

test("a session that never was a branch may push but not start goblins unless told otherwise", () => {
	const file = session("--repo--/2026_plain.jsonl", "plain");

	const defaults = reopen({ file, id: "plain", cwd: root }, "orc.jsonl", { name: "plain" });
	assert.deepEqual([defaults.remote, defaults.subagents], [true, false]);

	const chosen = reopen({ file, id: "plain", cwd: root }, "orc.jsonl", { name: "plain", remote: false, subagents: true, model: "anthropic/x" });
	assert.deepEqual([chosen.remote, chosen.subagents, chosen.model], [false, true, "anthropic/x"]);
	assert.equal(loadMeta(defaults.id), undefined);
});

test("adopting a live goblin of another Orc keeps its record, workspace and reports, and asks its process to take the new name", () => {
	const file = session("--repo--/2026_live-orc/forks/fresh-live.jsonl", "live-goblin", "/repo-owner-mr9");
	saveMeta(meta("live-branch", file, { remote: false, subagents: true, buf: 12 }));
	saveMeta(meta("stale-branch", file, { createdAt: "earlier" }));
	post("stale-branch", "to-receiver", { id: "stale-report", text: "Old news" });
	post("live-branch", "to-receiver", { id: "live-report", text: "Pushed !9" });

	const adopted = adopt({ file, id: "live-goblin", cwd: "/repo-owner-mr9" }, "orc.jsonl", { name: "goblin-9-loan-lots", remote: true });

	assert.deepEqual(
		loadMeta("live-branch"),
		{ ...meta("live-branch", file), name: "goblin-9-loan-lots", receiverFile: "orc.jsonl", remote: true, subagents: true, buf: 12, adopted: true },
	);
	assert.equal(adopted.id, "live-branch");
	assert.equal(fs.existsSync(branchDir("stale-branch")), false);
	assert.deepEqual(inbox("live-branch", "to-receiver").map(({ message }) => message.text).sort(), ["Old news", "Pushed !9"]);
	assert.deepEqual(readJson(adoptFile("live-goblin")), { branchId: "live-branch" });
	assert.deepEqual([takeName("live-branch"), takeName("live-branch")], ["goblin-9-loan-lots", undefined]);
});

test("adopting a live session that never was a goblin gives it a record that may push but not start goblins", () => {
	const file = session("--other--/2026_plain-live.jsonl", "plain-live", "/repo-other");

	const adopted = adopt({ file, id: "plain-live", cwd: "/repo-other" }, "orc.jsonl", { name: "goblin-3-intake" });

	assert.deepEqual(
		{ ...adopted, id: undefined, createdAt: undefined },
		{ id: undefined, createdAt: undefined, name: "goblin-3-intake", flow: "tool", cwd: "/repo-other", workerFile: file, receiverFile: "orc.jsonl", remote: true, subagents: false, adopted: true },
	);
	assert.equal(readJson(statusFile(adopted.id)).state, "idle");
	assert.deepEqual(readJson(adoptFile("plain-live")), { branchId: adopted.id });
	assert.equal(takeName(adopted.id), "goblin-3-intake");
});

test("a workspace is in use while another goblin or another live session works in it", () => {
	const dir = path.join(root, "shared-ws");
	fs.mkdirSync(path.join(dir, "sub"), { recursive: true });
	const own = session("--ws--/2026_own.jsonl", "own-session", dir);
	const closing = { ...meta("closing", own), cwd: dir, workspace: dir };
	saveMeta(closing);
	const presence = (id: string, name: string, cwd: string, file?: string) => ({ id, name, cwd, pid: process.pid, file });

	assert.deepEqual(workspaceUsers(closing, [presence("own-session", "closing", dir, own), presence("elsewhere", "far", root)]), []);
	assert.deepEqual(workspaceUsers(closing, [presence("visitor", "visitor", path.join(dir, "sub"))]), ["session visitor"]);

	saveMeta({ ...meta("sharer", "sharer.jsonl"), name: "sharer", cwd: path.join(dir, "sub"), workspace: undefined });
	assert.deepEqual(workspaceUsers(closing, []), ["goblin sharer"]);
});
