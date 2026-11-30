import { createConnection } from "node:net";
import { homedir } from "node:os";
import { join } from "node:path";

/** An actor of the dnd daemon, as `@` offers it. */
export type Actor = {
	name: string;
	/** The folder it works in: the one it borrows, else its own workspace. */
	folder: string;
	/** Free, else supervised by a parent. */
	free: boolean;
};

/** An actor as the daemon's `list` shows it (`Listed` in `../dnd/src/wire.rs`), in the fields used here. */
type Listed = {
	name: string;
	session: string;
	place: { borrowed: string } | { owned: { dir: string } };
	supervision: unknown;
	status: unknown;
};

/** The daemon's socket: `$DND_SOCKET`, else `~/.local/state/dnd/dnd.sock`. */
export function dndSocket(): string {
	return process.env.DND_SOCKET || join(homedir(), ".local", "state", "dnd", "dnd.sock");
}

function isDead(status: unknown): boolean {
	return typeof status === "object" && status !== null && "dead" in status;
}

/** The live actors of a `list` response, but the one in `sessionFile`, by name. */
export function liveActors(response: unknown, sessionFile: string | undefined): Actor[] {
	const listed = (response as { actors?: unknown } | undefined)?.actors;
	if (!Array.isArray(listed)) {
		return [];
	}
	return (listed as Listed[])
		.filter((actor) => !isDead(actor.status) && actor.session !== sessionFile)
		.map((actor) => ({
			name: actor.name,
			folder: "borrowed" in actor.place ? actor.place.borrowed : actor.place.owned.dir,
			free: actor.supervision === "free",
		}))
		.sort((a, b) => a.name.localeCompare(b.name));
}

/** The live actors the daemon at `socket` lists, but this session; none when it doesn't answer in `timeoutMs`. */
export function listActors(socket: string, sessionFile: string | undefined, timeoutMs: number): Promise<Actor[]> {
	return new Promise((resolve) => {
		const connection = createConnection(socket);
		let buffer = "";
		const finish = (actors: Actor[]) => {
			clearTimeout(timer);
			connection.destroy();
			resolve(actors);
		};
		const timer = setTimeout(() => finish([]), timeoutMs);

		connection.on("connect", () => connection.write(`${JSON.stringify({ command: "list" })}\n`));
		connection.on("data", (data) => {
			buffer += data;
			const end = buffer.indexOf("\n");
			if (end === -1) {
				return;
			}
			try {
				finish(liveActors(JSON.parse(buffer.slice(0, end)), sessionFile));
			} catch {
				finish([]);
			}
		});
		connection.on("error", () => finish([]));
		connection.on("close", () => finish([]));
	});
}
