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
 * What a goblin's fork keeps of its parent's active path: all of it but the parent's own dnd calls, notices and `/dnd`
 * forests, so the goblin doesn't continue them, and without signed thinking.
 */
export function forkedPath(entries: Entry[]): Entry[] {
	throw new Error(`todo: ${entries.length}`);
}
