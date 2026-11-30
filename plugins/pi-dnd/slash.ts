import type { UserCommand } from "./wire.ts";

/** What `/dnd <args>` asks for: the forest when there are no arguments, else a command for the user to send the daemon. */
export function slashCommand(args: string): UserCommand | undefined {
	throw new Error(`todo: ${args}`);
}
