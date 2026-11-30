import { describe, listFilter } from "./tool.ts";
import { LIST_STATUSES, type ListFilter, type Response, type UserCommand } from "./wire.ts";

const USAGE =
	"use /dnd [--cwd DIR] [--name GLOB] [--status S] [--under NAME] to show the actors (S is live, running, idle or dead), or /dnd forget <name> to drop a dead one";

const FLAGS = new Map<string, keyof ListFilter>([
	["--cwd", "cwd"],
	["--name", "name"],
	["--status", "status"],
	["--under", "under"],
]);

/** What `/dnd <args>` asks the daemon, with relative folders taken from `cwd`: `list` through the filters given, shown as the forest, or `forget`. */
export function slashCommand(args: string, cwd: string): UserCommand {
	const words = args.trim().split(/\s+/).filter(Boolean);
	if (words.length === 2 && words[0] === "forget") return { forget: words[1] };

	const given: Record<string, string> = {};
	for (let at = 0; at < words.length; at += 2) {
		const key = FLAGS.get(words[at]);
		const value = words[at + 1];
		if (!key || value === undefined || key in given) throw new Error(USAGE);
		given[key] = value;
	}
	if (given.status !== undefined && !(LIST_STATUSES as readonly string[]).includes(given.status)) throw new Error(USAGE);
	return { list: listFilter(given as ListFilter, cwd) };
}

/** A line `/dnd` shows, and how loud. */
export interface Notice {
	text: string;
	level: "info" | "warning";
}

/** Sends the command `/dnd <args>` asks for through `send`, with relative folders taken from `cwd`, and says how it
 * went; a `list`, which the caller shows as the forest, comes back unsent. An error shows its own message, which
 * names dnd already. */
export async function runSubcommand(
	args: string,
	cwd: string,
	send: (command: UserCommand) => Promise<Response>,
): Promise<Notice | { list: ListFilter }> {
	try {
		const command = slashCommand(args, cwd);
		if ("list" in command) return command;
		return { text: `dnd: ${describe(await send(command))}`, level: "info" };
	} catch (error) {
		return { text: (error as Error).message, level: "warning" };
	}
}
