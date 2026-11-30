import type { Actor, ActorId, Listed } from "./wire.ts";

/** One actor as `/dnd` shows it. */
export interface Row {
	actor: Listed;
	/** What it's doing in a few words, if its session says. */
	doing: string | undefined;
}

/** The footer status for an actor's live goblins (direct children not dead), or none when it has none. */
export function goblinStatus(actors: Actor[], me: ActorId): string | undefined {
	throw new Error("todo");
}

/** The forest, one line per actor indented by depth, the tree and the branch holding `me` first. */
export function forestLines(rows: Row[], me: ActorId): string[] {
	throw new Error("todo");
}
