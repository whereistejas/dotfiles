import fs from "node:fs";
import path from "node:path";
import { resolvePath } from "./policy.ts";
import { branchDir, listMetas, type Meta, messagesIn, newId, postTo, removeBranch, saveMeta, statusFile, writeJson } from "./store.ts";

/** A saved pi session: its file and what its header records. */
export interface Session {
	file: string;
	id: string;
	cwd: string;
}

export interface AdoptOptions {
	name: string;
	model?: string;
	remote?: boolean;
	subagents?: boolean;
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
export function adopt(session: Session, receiverFile: string, options: AdoptOptions): Meta {
	const previous = branchesOf(session.file);
	const last = previous.at(-1);
	const meta: Meta = {
		id: newId(), name: options.name, flow: "tool", cwd: session.cwd, workerFile: session.file, receiverFile, model: options.model,
		remote: options.remote ?? last?.remote ?? true, subagents: options.subagents ?? last?.subagents ?? false, resumed: true,
		createdAt: new Date().toISOString(),
	};
	saveMeta(meta);
	writeJson(statusFile(meta.id), { state: "idle" });
	for (const old of previous) {
		for (const { message } of messagesIn(path.join(branchDir(old.id), "to-receiver"))) {
			postTo(path.join(branchDir(meta.id), "to-receiver"), message);
		}
		removeBranch(old.id);
	}
	return meta;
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
