import { FOREST_TYPE } from "./forest.ts";
import { NOTICE_TYPE, TICK_TYPE } from "./inbox.ts";
import { TOOL_NAME } from "./tool.ts";

type Block = { type: string; id?: string; name?: string; redacted?: boolean; thinkingSignature?: string };

/** A session entry, as much of it as a fork reads. */
export type Entry = {
	type: string;
	id: string;
	parentId: string | null;
	cwd?: string;
	targetId?: string;
	firstKeptEntryId?: string;
	customType?: string;
	replacement?: { content?: unknown } | null;
	message?: { role?: string; content?: unknown; toolName?: string; toolCallId?: string };
};

/**
 * What a goblin's fork keeps of its parent's active path: all of it but the parent's own dnd calls, notices, golem ticks
 * and `/dnd` forests, so the goblin doesn't continue them, and without signed thinking.
 */
export function forkedPath(entries: Entry[]): Entry[] {
	const kept = dropOrchestration(entries);
	for (const entry of kept) stripSignedThinking(entry);
	return kept;
}

/** Signatures are bound to the session that produced them and are rejected after a fork. */
function stripSignedThinking(entry: Entry): void {
	const holder = entry.type === "context_edit" ? entry.replacement : entry.message;
	if (!holder || !Array.isArray(holder.content)) return;
	holder.content = (holder.content as Block[]).filter(
		(b) => b.type !== "redacted_thinking" && !(b.type === "thinking" && (b.redacted || b.thinkingSignature)),
	);
}

/** Drops `dnd` calls, notices, ticks and forests, and tool calls left without a result (the in-flight `dnd` call's siblings). */
function dropOrchestration(entries: Entry[]): Entry[] {
	const answered = new Set(entries.map((e) => e.message?.toolCallId).filter(Boolean));
	const droppedCalls = new Set<string>();
	for (const { message } of entries) {
		if (message?.role !== "assistant" || !Array.isArray(message.content)) continue;
		message.content = (message.content as Block[]).filter((b) => {
			const drop = b.type === "toolCall" && (b.name === TOOL_NAME || !answered.has(b.id));
			if (drop && b.id) droppedCalls.add(b.id);
			return !drop;
		});
	}
	return relink(entries, ({ type, customType, message }) => {
		if (type === "custom_message") return customType !== NOTICE_TYPE;
		if (type === "custom") return customType !== FOREST_TYPE && customType !== TICK_TYPE;
		if (message?.role === "toolResult") return !droppedCalls.has(message.toolCallId ?? "");
		if (message?.role === "assistant") return (message.content as Block[]).length > 0;
		return true;
	});
}

/** The fork is one linear path, so removing entries only needs the parent chain and id references redone. */
function relink(entries: Entry[], keep: (e: Entry) => boolean): Entry[] {
	const ids = new Set(entries.filter(keep).map((e) => e.id));
	const nextKept = new Map<string, string>();
	let next: string | undefined;
	for (const { id } of [...entries].reverse()) {
		if (ids.has(id)) next = id;
		else if (next) nextKept.set(id, next);
	}
	const out = entries.filter((e) => ids.has(e.id) && (!e.targetId || ids.has(e.targetId)));
	out.forEach((entry, i) => {
		entry.parentId = i === 0 ? null : out[i - 1].id;
		if (entry.firstKeptEntryId && !ids.has(entry.firstKeptEntryId)) {
			entry.firstKeptEntryId = nextKept.get(entry.firstKeptEntryId) ?? entry.id;
		}
	});
	return out;
}
