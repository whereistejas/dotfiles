import net from "node:net";

import type { ActorCommand, DaemonLine, Hello, PiLine, Response, UserCommand } from "./wire.ts";

export type Pushed = Exclude<DaemonLine, { response: Response }>;

export interface ConnectionOptions {
	socket: string;
	/** Asked again on every connect, so a reconnect says the current name. */
	hello: () => Hello;
	onLine: (line: Pushed) => void;
	/** Called on every connect, once the hello and the lines that waited for it are out. */
	onConnect?: () => void;
	/** The first and the longest wait between attempts to connect, in milliseconds. */
	backoff?: { first: number; max: number };
}

type Pending = { resolve: (response: Response) => void; reject: (error: Error) => void };

/** Sends a command for the user on a connection of its own, as the daemon takes one, and resolves to its response. */
export function userCommand(socket: string, command: UserCommand): Promise<Response> {
	return new Promise((resolve, reject) => {
		const connection = net.createConnection(socket);
		let buffer = "";
		connection.on("connect", () => connection.write(`${JSON.stringify({ command })}\n`));
		connection.on("data", (data) => {
			buffer += data.toString();
			const end = buffer.indexOf("\n");
			if (end < 0) return;
			resolve(JSON.parse(buffer.slice(0, end)) as Response);
			connection.destroy();
		});
		// Only the first of these settles the promise: an error comes before its close, and the response before both.
		connection.on("error", () => reject(new Error(`the dnd daemon isn't running: nothing listens on ${socket}`)));
		connection.on("close", () => reject(new Error("the dnd daemon went away before it answered")));
	});
}

/**
 * A pi's connection to the daemon. It keeps trying while the daemon is down and says hello on every connect, and
 * never makes pi wait: lines sent meanwhile go out after the next hello, and a command fails at once.
 */
export class Connection {
	private readonly options: ConnectionOptions;
	private readonly backoff: { first: number; max: number };
	private socket: net.Socket | undefined;
	private connected = false;
	private stopped = true;
	private wait: number;
	private retry: NodeJS.Timeout | undefined;
	private readonly unsent: PiLine[] = [];
	private readonly pending: Pending[] = [];

	constructor(options: ConnectionOptions) {
		this.options = options;
		this.backoff = options.backoff ?? { first: 250, max: 5000 };
		this.wait = this.backoff.first;
	}

	start(): void {
		this.stopped = false;
		this.connect();
	}

	stop(): void {
		this.stopped = true;
		clearTimeout(this.retry);
		this.socket?.destroy();
	}

	send(line: PiLine): void {
		if (this.connected) this.write(line);
		else this.unsent.push(line);
	}

	/** The daemon answers commands in the order it gets them. */
	command(command: ActorCommand): Promise<Response> {
		if (!this.connected) return Promise.reject(new Error(`the dnd daemon isn't running: nothing listens on ${this.options.socket}`));
		return new Promise((resolve, reject) => {
			this.pending.push({ resolve, reject });
			this.write({ command });
		});
	}

	private connect() {
		const socket = net.createConnection(this.options.socket);
		this.socket = socket;
		let buffer = "";

		socket.on("connect", () => {
			this.connected = true;
			this.wait = this.backoff.first;
			this.write({ pi: this.options.hello() });
			for (const line of this.unsent.splice(0)) this.write(line);
			this.options.onConnect?.();
		});
		socket.on("data", (data) => {
			buffer += data.toString();
			for (let end = buffer.indexOf("\n"); end >= 0; end = buffer.indexOf("\n")) {
				this.receive(JSON.parse(buffer.slice(0, end)) as DaemonLine);
				buffer = buffer.slice(end + 1);
			}
		});
		// A `close` follows every error, and handles it.
		socket.on("error", () => {});
		socket.on("close", () => {
			this.connected = false;
			for (const { reject } of this.pending.splice(0)) reject(new Error("the dnd daemon went away before it answered"));
			if (this.stopped) return;
			this.retry = setTimeout(() => this.connect(), this.wait);
			this.wait = Math.min(this.wait * 2, this.backoff.max);
		});
	}

	private receive(line: DaemonLine) {
		if (typeof line === "object" && "response" in line) this.pending.shift()?.resolve(line.response);
		else this.options.onLine(line);
	}

	private write(line: unknown) {
		this.socket?.write(`${JSON.stringify(line)}\n`);
	}
}
