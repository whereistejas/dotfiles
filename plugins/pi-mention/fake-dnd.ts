import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

export type FakeDnd = { socket: string; lines: string[]; close: () => void };

/** An actor as the daemon's `list` shows it, in `/work/<name>`, free and idle unless `fields` say otherwise. */
export function listed(name: string, fields: object = {}): object {
	return {
		id: `id-${name}`,
		name,
		session: `/sessions/${name}.jsonl`,
		place: { borrowed: `/work/${name}` },
		pane: "rex:block:1",
		supervision: "free",
		status: "idle",
		processes: 0,
		...fields,
	};
}

export const supervised = { supervised: { parent: "id-orc", caps: { force_push: false, subagents: false, tools: "all" } } };

/** A dnd daemon on a temporary socket that records each line and answers it with `reply`, or never when it's undefined. */
export async function fakeDnd(reply: string | undefined): Promise<FakeDnd> {
	const dir = fs.mkdtempSync(path.join(os.tmpdir(), "pi-mention-dnd-"));
	const socket = path.join(dir, "dnd.sock");
	const lines: string[] = [];
	const connections = new Set<net.Socket>();
	const server = net.createServer((connection) => {
		connections.add(connection);
		connection.on("close", () => connections.delete(connection));
		let buffer = "";
		connection.on("data", (data) => {
			buffer += data;
			const end = buffer.indexOf("\n");
			if (end === -1) {
				return;
			}
			lines.push(buffer.slice(0, end));
			if (reply !== undefined) {
				connection.end(`${reply}\n`);
			}
		});
	});
	await new Promise<void>((resolve) => server.listen(socket, resolve));
	return {
		socket,
		lines,
		close: () => {
			for (const connection of connections) connection.destroy();
			server.close();
			fs.rmSync(dir, { recursive: true, force: true });
		},
	};
}
