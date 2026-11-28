import type { ActorCommand, DaemonLine, Hello, PiLine, Response } from "./wire.ts";

export type Pushed = Exclude<DaemonLine, { response: Response }>;

export interface ConnectionOptions {
	socket: string;
	/** Asked again on every connect, so a reconnect says the current name. */
	hello: () => Hello;
	onLine: (line: Pushed) => void;
	/** The first and the longest wait between attempts to connect, in milliseconds. */
	backoff?: { first: number; max: number };
}

/**
 * A pi's connection to the daemon. It keeps trying while the daemon is down and says hello on every connect, and
 * never makes pi wait: lines sent meanwhile go out after the next hello, and a command fails at once.
 */
export class Connection {
	constructor(options: ConnectionOptions) {
		throw new Error("todo");
	}

	start(): void {
		throw new Error("todo");
	}

	stop(): void {
		throw new Error("todo");
	}

	send(line: PiLine): void {
		throw new Error("todo");
	}

	/** The daemon answers commands in the order it gets them. */
	command(command: ActorCommand): Promise<Response> {
		throw new Error("todo");
	}
}
