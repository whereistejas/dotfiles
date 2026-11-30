/** An actor of the dnd daemon, as `@` offers it. */
export type Actor = {
	name: string;
	/** The folder it works in: the one it borrows, else its own workspace. */
	folder: string;
	/** Free, else supervised by a parent. */
	free: boolean;
};

/** The daemon's socket: `$DND_SOCKET`, else `~/.local/state/dnd/dnd.sock`. */
export function dndSocket(): string {
	throw new Error("todo");
}

/** The live actors of a `list` response, but the one in `sessionFile`, by name. */
export function liveActors(response: unknown, sessionFile: string | undefined): Actor[] {
	throw new Error("todo");
}

/** The live actors the daemon at `socket` lists, but this session; none when it doesn't answer in `timeoutMs`. */
export async function listActors(socket: string, sessionFile: string | undefined, timeoutMs: number): Promise<Actor[]> {
	throw new Error("todo");
}
