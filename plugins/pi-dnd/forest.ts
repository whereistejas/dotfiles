import type { Actor, ActorId, Listed } from "./wire.ts";

/** One actor as `/dnd` shows it. */
export interface Row {
	actor: Listed;
	/** What it's doing in a few words, if its session says. */
	doing: string | undefined;
}

/** What `/dnd` colours: a running or starting status, and the line of dead actors. */
export type Tone = "running" | "starting" | "dead";

/** Styles `text` in `tone`'s colour. */
export type Paint = (tone: Tone, text: string) => string;

/** The footer status for an actor's live goblins (direct children not dead), or none when it has none. */
export function goblinStatus(actors: Actor[], me: ActorId): string | undefined {
	const live = actors.filter((actor) => parentOf(actor) === me && typeof actor.status === "string").length;
	return live > 0 ? `🔴 ${live}` : undefined;
}

/**
 * The live actors as a tree under their Orcs, the tree and the branch holding `me` first, in aligned columns: name,
 * status, folder and what each is doing; then one line folding every dead actor. No line is wider than `width` cells.
 */
export function forestLines(_rows: Row[], _me: ActorId, _width: number, _paint: Paint): string[] {
	throw new Error("todo");
}

function parentOf(actor: Actor | undefined): ActorId | undefined {
	return actor && actor.supervision !== "free" ? actor.supervision.supervised.parent : undefined;
}
