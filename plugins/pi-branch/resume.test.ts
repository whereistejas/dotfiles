import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import { root } from "./test-hooks.ts";

const { adopt, locateSession } = await import("./resume.ts");
const { branchDir, inbox, loadMeta, post, readJson, saveMeta, statusFile } = await import("./store.ts");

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

	const adopted = adopt({ file, id: "goblin-2", cwd: "/repo-owner-mr7" }, "orc.jsonl", { name: "owner-mr7" });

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

	const defaults = adopt({ file, id: "plain", cwd: root }, "orc.jsonl", { name: "plain" });
	assert.deepEqual([defaults.remote, defaults.subagents], [true, false]);

	const chosen = adopt({ file, id: "plain", cwd: root }, "orc.jsonl", { name: "plain", remote: false, subagents: true, model: "anthropic/x" });
	assert.deepEqual([chosen.remote, chosen.subagents, chosen.model], [false, true, "anthropic/x"]);
	assert.equal(loadMeta(defaults.id), undefined);
});
