import path from "node:path";

import type { Actor, ActorId, Listed } from "./wire.ts";

/** One actor as `/dnd` shows it. */
export interface Row {
	actor: Listed;
	/** What it's doing in a few words, if its session says. */
	doing: string | undefined;
}

/** The footer status for an actor's live goblins (direct children not dead), or none when it has none. */
export function goblinStatus(actors: Actor[], me: ActorId): string | undefined {
	const live = actors.filter((actor) => parentOf(actor) === me && typeof actor.status === "string").length;
	return live > 0 ? `🔴 ${live}` : undefined;
}

/** The forest, one line per actor indented by depth, the tree and the branch holding `me` first. */
export function forestLines(rows: Row[], me: ActorId): string[] {
	const ids = new Set(rows.map((row) => row.actor.id));
	const mine = new Set<ActorId>();
	for (let id: ActorId | undefined = me; id !== undefined && !mine.has(id); ) {
		mine.add(id);
		id = parentOf(rows.find((row) => row.actor.id === id)?.actor);
	}
	const mineFirst = (siblings: Row[]) => [...siblings.filter((row) => mine.has(row.actor.id)), ...siblings.filter((row) => !mine.has(row.actor.id))];

	const lines: string[] = [];
	const walk = (row: Row, depth: number) => {
		lines.push(`${"  ".repeat(depth)}${line(row)}`);
		for (const child of mineFirst(rows.filter((other) => parentOf(other.actor) === row.actor.id))) walk(child, depth + 1);
	};
	for (const root of mineFirst(rows.filter((row) => !ids.has(parentOf(row.actor) ?? "")))) walk(root, 0);
	return lines;
}

function line({ actor, doing }: Row): string {
	const icon = actor.supervision === "free" ? "⚫" : "🔴";
	const status = typeof actor.status === "string" ? actor.status : "dead";
	const folder = "borrowed" in actor.place ? actor.place.borrowed : actor.place.owned.dir;
	const parts = [`${icon} ${actor.name}`, status, path.basename(folder)];
	if (doing) parts.push(doing);
	if (actor.processes > 0) parts.push(`${actor.processes} bg`);
	return parts.join(" · ");
}

function parentOf(actor: Actor | undefined): ActorId | undefined {
	return actor && actor.supervision !== "free" ? actor.supervision.supervised.parent : undefined;
}
