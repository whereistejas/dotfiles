import path from "node:path";

import { type Actor, type ActorId, isLive, type Listed, type Live, supervisorOf } from "./wire.ts";

const GAP = "  ";
const GRAPHEMES = new Intl.Segmenter();
/** What a terminal draws two cells wide: emoji, like the ⚫ and 🔴 before a name. */
const WIDE = /\p{Emoji_Presentation}|\uFE0F/u;

/** The custom entry `/dnd` shows the forest as: drawn in the transcript, never sent to the model. */
export const FOREST_TYPE = "dnd-forest";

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

type LiveRow = Row & { actor: { status: Live } };

/** A stretch of a line, in its tone if it has one. */
interface Part {
	text: string;
	tone?: Tone;
}

/**
 * The footer status for an actor's live goblins and golems (direct children not dead), each counted apart behind its
 * marker and left out while it's zero, or none when it has neither.
 */
export function footerStatus(actors: Actor[], me: ActorId): string | undefined {
	const live = actors.filter((actor) => parentOf(actor) === me && isLive(actor.status));
	const golems = live.filter(isGolem).length;
	const counts = [`🔴 ${live.length - golems}`, `🟡 ${golems}`].filter((count) => !count.endsWith(" 0"));
	return counts.length > 0 ? counts.join(" ") : undefined;
}

/**
 * The live actors as a tree under their Orcs, the tree and the branch holding `me` first, in aligned columns: name,
 * status, folder and what each is doing; then one line folding every dead actor. No line is wider than `width` cells.
 */
export function forestLines(rows: Row[], me: ActorId, width: number, paint: Paint): string[] {
	const live = rows.filter((row): row is LiveRow => isLive(row.actor.status));
	const dead = rows.filter((row) => !isLive(row.actor.status)).map((row) => row.actor.name);

	const lines = tree(live, me).map(({ prefix, row: { actor, doing } }) => ({
		name: `${prefix}${marker(actor)} ${actor.name}`,
		status: actor.status,
		folder: path.basename("borrowed" in actor.place ? actor.place.borrowed : actor.place.owned.dir),
		doing,
		bg: actor.processes > 0 ? `· ${actor.processes} bg` : undefined,
	}));
	const nameWidth = Math.max(...lines.map((line) => cells(line.name)));
	const statusWidth = Math.max(...lines.map((line) => cells(line.status)));
	const folderWidth = Math.max(...lines.map((line) => cells(line.folder)));

	const shown = lines.map(({ name, status, folder, doing, bg }) => {
		const head = `${pad(name, nameWidth)}${GAP}`;
		const columns = `${" ".repeat(statusWidth - cells(status))}${GAP}${pad(folder, folderWidth)}${GAP}`;
		const room = width - cells(`${head}${status}${columns}`) - (bg ? cells(bg) + 1 : 0);
		const summary = [doing && fit([{ text: doing }], room, paint), bg].filter(Boolean).join(" ");
		const tone = status === "idle" ? undefined : status;
		return fit([{ text: head }, { text: status, tone }, { text: `${columns}${summary}`.trimEnd() }], width, paint);
	});
	if (dead.length > 0) shown.push(fit([{ text: deadLine(dead, width), tone: "dead" }], width, paint));
	return shown;
}

function isGolem(actor: Actor): boolean {
	return typeof actor.supervision === "object" && "golem" in actor.supervision;
}

/** ⚫ for a root, 🔴 for a goblin and 🟡 for a golem. */
function marker(actor: Actor): string {
	return actor.supervision === "free" ? "⚫" : isGolem(actor) ? "🟡" : "🔴";
}

/** The rows depth first under their parents, each behind the prefix that draws its place, the tree and the branch holding `me` first. */
function tree<R extends Row>(rows: R[], me: ActorId): { prefix: string; row: R }[] {
	const ids = new Set(rows.map((row) => row.actor.id));
	const mine = new Set<ActorId>();
	for (let id: ActorId | undefined = me; id !== undefined && !mine.has(id); ) {
		mine.add(id);
		id = parentOf(rows.find((row) => row.actor.id === id)?.actor);
	}
	const mineFirst = (siblings: R[]) => [...siblings.filter((row) => mine.has(row.actor.id)), ...siblings.filter((row) => !mine.has(row.actor.id))];

	const branches: { prefix: string; row: R }[] = [];
	const walk = (row: R, prefix: string, indent: string) => {
		branches.push({ prefix, row });
		const children = mineFirst(rows.filter((other) => parentOf(other.actor) === row.actor.id));
		children.forEach((child, i) => {
			const last = i === children.length - 1;
			walk(child, `${indent}${last ? "└─ " : "├─ "}`, `${indent}${last ? "   " : "│  "}`);
		});
	};
	for (const root of mineFirst(rows.filter((row) => !ids.has(parentOf(row.actor) ?? "")))) walk(root, "", "");
	return branches;
}

/** `N dead: name, name, …`, naming as many as fit `width`. */
function deadLine(names: string[], width: number): string {
	const line = (named: number) => `  ${names.length} dead: ${[...names.slice(0, named), ...(named < names.length ? ["…"] : [])].join(", ")}`;
	let named = names.length;
	while (named > 0 && cells(line(named)) > width) named--;
	return line(named);
}

/** The parts joined, each painted in its tone, and cut with `…` to at most `width` cells. */
function fit(parts: Part[], width: number, paint: Paint): string {
	let room = cells(parts.map((part) => part.text).join("")) > width ? width - 1 : width;
	let line = "";
	for (const { text, tone } of parts) {
		const kept = take(text, room);
		const piece = kept === text ? kept : `${kept}…`;
		line += tone ? paint(tone, piece) : piece;
		if (kept !== text) break;
		room -= cells(kept);
	}
	return line;
}

/** The longest start of `text` at most `room` cells wide. */
function take(text: string, room: number): string {
	let kept = "";
	let used = 0;
	for (const { segment } of GRAPHEMES.segment(text)) {
		used += cells(segment);
		if (used > room) break;
		kept += segment;
	}
	return kept;
}

function pad(text: string, width: number): string {
	return `${text}${" ".repeat(width - cells(text))}`;
}

function cells(text: string): number {
	let width = 0;
	for (const { segment } of GRAPHEMES.segment(text)) width += WIDE.test(segment) ? 2 : 1;
	return width;
}

function parentOf(actor: Actor | undefined): ActorId | undefined {
	return actor && supervisorOf(actor.supervision);
}
