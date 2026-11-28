import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

/** A daemon for tests on a temporary socket: it records the lines each pi sends and pushes lines back. */
export class FakeDaemon {
	readonly lines: unknown[] = [];
	private readonly server: net.Server;
	private readonly sockets = new Set<net.Socket>();
	private readonly waiters: { count: number; resolve: () => void }[] = [];
	private answer: (line: unknown) => unknown;

	private constructor(answer: (line: unknown) => unknown) {
		this.answer = answer;
		this.server = net.createServer((socket) => {
			this.sockets.add(socket);
			socket.on("close", () => this.sockets.delete(socket));
			let buffer = "";
			socket.on("data", (data) => {
				buffer += data.toString();
				for (let end = buffer.indexOf("\n"); end >= 0; end = buffer.indexOf("\n")) {
					const line = JSON.parse(buffer.slice(0, end));
					buffer = buffer.slice(end + 1);
					this.lines.push(line);
					const reply = this.answer(line);
					if (reply !== undefined) socket.write(`${JSON.stringify(reply)}\n`);
					this.wake();
				}
			});
		});
	}

	/** `answer` returns the line to send back to each line a pi sends, if any. */
	static async listen(socket: string, answer: (line: unknown) => unknown = () => undefined): Promise<FakeDaemon> {
		const daemon = new FakeDaemon(answer);
		await new Promise<void>((resolve) => daemon.server.listen(socket, resolve));
		return daemon;
	}

	/** Resolves once `count` lines in all have arrived. */
	received(count: number): Promise<unknown[]> {
		return new Promise((resolve) => {
			this.waiters.push({ count, resolve: () => resolve(this.lines.slice(0, count)) });
			this.wake();
		});
	}

	push(line: unknown): void {
		for (const socket of this.sockets) socket.write(`${JSON.stringify(line)}\n`);
	}

	async close(): Promise<void> {
		for (const socket of this.sockets) socket.destroy();
		await new Promise((resolve) => this.server.close(resolve));
	}

	private wake() {
		for (const waiter of this.waiters.filter((w) => this.lines.length >= w.count)) {
			this.waiters.splice(this.waiters.indexOf(waiter), 1);
			waiter.resolve();
		}
	}
}

export const tempSocket = () => path.join(fs.mkdtempSync(path.join(os.tmpdir(), "pi-dnd-")), "dnd.sock");
