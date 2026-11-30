import fs from "node:fs";
import path from "node:path";
import { SessionManager } from "@earendil-works/pi-coding-agent";

import { type Entry, forkedPath } from "./forked.ts";

export interface ForkOptions {
	parentFile: string;
	leafId: string;
	cwd: string;
}

/**
 * Copies the active path of `parentFile` up to `leafId` into a new session file for a goblin and returns its path.
 * It keeps what `forkedPath` keeps.
 */
export function forkSession(opts: ForkOptions): string {
	// A separate manager: forking through the live one would redirect the running session to the fork.
	const manager = SessionManager.open(opts.parentFile, forksDir(opts.parentFile));
	const file = manager.createBranchedSession(opts.leafId);
	if (!file) throw new Error("pi did not create a fork file");

	const [header, ...entries] = fs.existsSync(file)
		? fs.readFileSync(file, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l) as Entry)
		: ([manager.getHeader(), ...manager.getEntries()] as Entry[]);

	header.cwd = fs.realpathSync(opts.cwd);
	const kept = forkedPath(entries);
	fs.writeFileSync(file, `${[header, ...kept].map((e) => JSON.stringify(e)).join("\n")}\n`);
	return file;
}

/** Kept out of the parent's session directory so `pi -c` doesn't resume a fork. */
function forksDir(parentFile: string): string {
	return path.join(path.dirname(parentFile), path.basename(parentFile, ".jsonl"), "forks");
}
