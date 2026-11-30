import type { UserCommand } from "./wire.ts";

/** What `/dnd <args>` asks for: the forest when there are no arguments, else a command for the user to send the daemon. */
export function slashCommand(args: string): UserCommand | undefined {
	const words = args.trim().split(/\s+/).filter(Boolean);
	if (words.length === 0) return undefined;
	if (words.length === 2 && words[0] === "forget") return { forget: words[1] };
	throw new Error("use /dnd to show the actors, or /dnd forget <name> to drop a dead one");
}
