import type { UserCommand } from "./wire.ts";

/** What `/dnd <args>` asks the daemon, with relative folders taken from `cwd`: `list` through the filters given, shown as the forest, or `forget`. */
export function slashCommand(args: string, cwd: string): UserCommand {
	throw new Error(`todo: ${args} in ${cwd}`);
}
