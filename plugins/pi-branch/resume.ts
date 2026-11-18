import fs from "node:fs";
import path from "node:path";
import type { Presence } from "./mailbox.ts";
import { resolvePath } from "./policy.ts";
import {
	adoptFile, branchDir, listMetas, type Meta, messagesIn, newId, postTo, removeBranch, requestName, saveMeta, statusFile, writeJson,
} from "./store.ts";

/** A saved pi session: its file and what its header records. */
export interface Session {
	file: string;
	id: string;
	cwd: string;
}

export interface AdoptOptions {
	name: string;
	remote?: boolean;
	subagents?: boolean;
}

export interface ReopenOptions extends AdoptOptions {
	model?: string;
}

/**
 * The session `target` names: a file path, or a full id. Branch sessions live in their parent's `forks/`, often as
 * `fresh-*.jsonl`, where pi's own `--session <id>` lookup doesn't reach, so ids are matched against every header.
 */
export function locateSession(target: string, sessionsRoot: string, cwd: string): Session {
	if (target.includes("/") || target.endsWith(".jsonl")) {
		const file = resolvePath(target, cwd);
		const header = fs.existsSync(file) ? headerOf(file) : undefined;
		if (!header) throw new Error(`no session file at ${file}`);
		return { file, ...header };
	}
	const files = fs.existsSync(sessionsRoot)
		? fs.readdirSync(sessionsRoot, { recursive: true, encoding: "utf8" }).filter((f) => f.endsWith(".jsonl"))
		: [];
	for (const relative of files) {
		const file = path.join(sessionsRoot, relative);
		const header = headerOf(file);
		if (header?.id === target) return { file, ...header };
	}
	throw new Error(`no session with id ${target} under ${sessionsRoot}`);
}

/**
 * Makes `session` a branch reporting to `receiverFile`. Earlier branches of it stop existing, but reports they hadn't
 * delivered move to the new one. Their workspaces stay where they are: the new branch never removes its folder.
 */
export function reopen(session: Session, receiverFile: string, options: ReopenOptions): Meta {
	const previous = branchesOf(session.file);
	const meta = { ...newBranch(session, receiverFile, options, previous.at(-1)), model: options.model, resumed: true };
	saveMeta(meta);
	writeJson(statusFile(meta.id), { state: "idle" });
	absorb(meta, previous);
	return meta;
}

/**
 * Makes the live `session` a branch reporting to `receiverFile`. Its newest branch record, if it has one, stays (same id,
 * workspace and permissions unless given) so its process keeps reporting there even on an older version of this
 * extension; the others go, their undelivered reports moving to it. Its process takes the new name and record when it
 * next polls, or attaches.
 */
export function adopt(session: Session, receiverFile: string, options: AdoptOptions): Meta {
	const previous = branchesOf(session.file);
	const kept = previous.at(-1);
	const meta: Meta = kept
		? { ...kept, name: options.name, receiverFile, remote: options.remote ?? kept.remote, subagents: options.subagents ?? kept.subagents, adopted: true }
		: { ...newBranch(session, receiverFile, options), adopted: true };
	saveMeta(meta);
	if (!kept) writeJson(statusFile(meta.id), { state: "idle" });
	absorb(meta, previous.filter((m) => m.id !== meta.id));
	requestName(meta.id, options.name);
	writeJson(adoptFile(session.id), { branchId: meta.id });
	return meta;
}

/** Who else works in `meta`'s workspace: other branches, and live sessions other than its own worker's. */
export function workspaceUsers(meta: Meta, live: Presence[]): string[] {
	if (!meta.workspace) return [];
	const inside = (dir: string) => !path.relative(meta.workspace as string, dir).startsWith("..");
	return [
		...listMetas().filter((m) => m.id !== meta.id && inside(m.workspace ?? m.cwd)).map((m) => `goblin ${m.name}`),
		...live.filter((s) => !(s.file && samePath(s.file, meta.workerFile)) && inside(s.cwd)).map((s) => `session ${s.name}`),
	];
}

const newBranch = (session: Session, receiverFile: string, options: AdoptOptions, last?: Meta): Meta => ({
	id: newId(), name: options.name, flow: "tool", cwd: session.cwd, workerFile: session.file, receiverFile,
	remote: options.remote ?? last?.remote ?? true, subagents: options.subagents ?? last?.subagents ?? false,
	createdAt: new Date().toISOString(),
});

/** Deletes `others`, moving the reports they hadn't delivered to `meta`. */
function absorb(meta: Meta, others: Meta[]): void {
	for (const old of others) {
		for (const { message } of messagesIn(path.join(branchDir(old.id), "to-receiver"))) {
			postTo(path.join(branchDir(meta.id), "to-receiver"), message);
		}
		removeBranch(old.id);
	}
}

/** The branches `file` already works for, oldest first. */
export const branchesOf = (file: string) =>
	listMetas()
		.filter((m) => samePath(m.workerFile, file))
		.sort((a, b) => a.createdAt.localeCompare(b.createdAt));

export const samePath = (a: string, b: string) => a === b || (fs.existsSync(a) && fs.existsSync(b) && fs.realpathSync(a) === fs.realpathSync(b));

function headerOf(file: string): Omit<Session, "file"> | undefined {
	const buffer = Buffer.alloc(4096);
	const fd = fs.openSync(file, "r");
	const read = fs.readSync(fd, buffer, 0, buffer.length, 0);
	fs.closeSync(fd);
	try {
		const header = JSON.parse(buffer.subarray(0, read).toString().split("\n")[0]) as { type?: string; id?: string; cwd?: string };
		return header.type === "session" && header.id && header.cwd ? { id: header.id, cwd: header.cwd } : undefined;
	} catch {
		return undefined;
	}
}
