import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

/** A pi-branch goblin of the session: what its records under `~/.pi/agent/branches/<id>/` say. */
export type Goblin = {
	name: string;
	/** The merge request a `goblin-<mr>-<mr-desc>` name points at. */
	mr?: number;
	/** exited, running, idle, cancelled, or starting before the worker has written a status. */
	state: string;
	cwd: string;
};

function readJson<T>(file: string): T | undefined {
	try {
		return JSON.parse(readFileSync(file, "utf8")) as T;
	} catch {
		return undefined;
	}
}

/** The goblins that report to `sessionFile`, in pi-branch's store at `root`, by name. */
export function goblinsOf(sessionFile: string, root: string): Goblin[] {
	if (!existsSync(root)) {
		return [];
	}
	return readdirSync(root)
		.flatMap((id) => {
			const meta = readJson<{ name: string; receiverFile: string; workspace?: string; cwd: string }>(join(root, id, "meta.json"));
			if (meta?.receiverFile !== sessionFile) {
				return [];
			}
			const mr = meta.name.match(/^goblin-(\d+)-/)?.[1];
			const state = existsSync(join(root, id, "exit.json"))
				? "exited"
				: (readJson<{ state: string }>(join(root, id, "status.json"))?.state ?? "starting");
			return [{ name: meta.name, mr: mr ? Number(mr) : undefined, state, cwd: meta.workspace ?? meta.cwd }];
		})
		.sort((a, b) => a.name.localeCompare(b.name));
}
