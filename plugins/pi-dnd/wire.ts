/**
 * The JSON lines on `dnd.sock`, as `plugins/dnd/src/wire.rs` and the types it uses serialize them. serde writes a
 * unit variant as its name and any other variant as an object with one key, its name.
 */

export type ActorId = string;
export type MessageId = string;

export interface Hello {
	actor: ActorId;
	name: string;
	session: string;
	cwd: string;
	/** The Rex block pi runs in, as `rex:<block id>`, like `rex:block:01a2…`. */
	pane: string;
	/** pi's process, so the daemon finds what runs under it. */
	pid: number;
}

export type Opening = { pi: Hello } | { command: UserCommand };

/** What the user asks, one command per connection. */
export type UserCommand =
	| { start: Spawn }
	| { resume: string }
	| { send: { to: string; message: Outgoing } }
	| { peek: string }
	| { list: ListFilter }
	| { close: string }
	| { forget: string };

export type PiLine = "started" | { accepted: MessageId } | { consumed: MessageId } | { settled: Outcome } | { command: ActorCommand };

export type DaemonLine = { deliver: Envelope } | { supervision: Supervision } | { renamed: string } | { response: Response };

export type Response = "done" | { spawned: ActorId } | { actors: Listed[] } | { progress: string } | { refused: string };

export type WhenBusy = "steer" | "queue";

export interface Outgoing {
	id: MessageId;
	text: string;
	when_busy: WhenBusy;
}

export type Context = { fork: string } | "fresh";

export type Folder = { borrow: string } | { new_workspace: { from: string } };

export interface Spawn {
	name: string;
	context: Context;
	folder: Folder;
	model?: string;
	task: Outgoing;
}

/** What a maker sets about a golem's time, each a span like `5m`; the daemon defaults what's absent. */
export interface GolemTiming {
	every?: string;
	timeout?: string;
	until?: string;
}

export type ActorCommand =
	| { spawn: Spawn & { caps: Caps } }
	| { golem: GolemTiming & { name: string; task: string; model: string } }
	| { adopt: { actor: string; caps: Caps } }
	| { free: string }
	| { resume: string }
	| { send: { to: string; message: Outgoing } }
	| { peek: string }
	| { list: ListFilter }
	| { close: string };

export const LIST_STATUSES = ["live", "running", "idle", "dead"] as const;

/** Which actors `list` shows: those every filter given admits. */
export interface ListFilter {
	/** Actors whose folder, or whose workspace's source repo, is this absolute folder or under it. */
	cwd?: string;
	/** A glob over names: `*` matches any run of characters, `?` any one. */
	name?: string;
	status?: (typeof LIST_STATUSES)[number];
	/** An actor and its goblins, all the way down, by name or id. */
	under?: string;
}

export interface Caps {
	force_push: boolean;
	subagents: boolean;
	tools: Tools;
}

export type Tools = "all" | { only: string[] };

/** A golem's policy and schedule, as the daemon keeps them. The extension reads the maker, model and timeout. */
export interface Golem {
	maker: ActorId;
	/** `provider/id[:thinking]`, locked for the golem's whole life. */
	model: string;
	prompt: string;
	/** A span like `30s`. */
	timeout: string;
	every: string;
	until: SystemTime;
	next: SystemTime;
}

/** serde's form of a `SystemTime`. */
export interface SystemTime {
	secs_since_epoch: number;
	nanos_since_epoch: number;
}

export type Supervision = "free" | { supervised: { parent: ActorId; caps: Caps } } | { golem: Golem };

/** The actor a supervision answers to: a goblin's parent, a golem's maker. */
export function supervisorOf(supervision: Supervision): ActorId | undefined {
	if (supervision === "free") return undefined;
	return "supervised" in supervision ? supervision.supervised.parent : supervision.golem.maker;
}

export type Sender = "user" | "daemon" | { actor: ActorId };

export interface Envelope {
	id: MessageId;
	from: Sender;
	to: ActorId;
	body: Body;
	at: SystemTime;
	/** The names of the actors it mentions, as they were when it was sent. An older daemon doesn't send them. */
	names?: Record<ActorId, string>;
}

export type Body =
	| { input: { text: string; when_busy: WhenBusy } }
	| { request: { text: string; when_busy: WhenBusy } }
	| { reply: { re: MessageId; outcome: Outcome } }
	| { report: Outcome }
	| { tick: Outcome }
	| { down: { actor: ActorId; exit: Exit } }
	| { notice: Notice };

export type Outcome = { answered: { text: string; transcript: string } } | { cancelled: { partial: string | null } };

export type Notice = "freed" | { adopted: { by: ActorId } };

export interface Exit {
	code: number | null;
	tail: string[];
}

/** `removed` holds, while closing has the workspace removed, the jj change ids its working copy sat on. */
export type Place = { borrowed: string } | { owned: { dir: string; source: string; removed?: string[] } };

/** An actor is dead once it exited or was closed. */
export type Status = "starting" | "running" | "idle" | "closed" | { dead: Exit };

/** A status whose pi is still there. */
export type Live = Exclude<Status, "closed" | { dead: unknown }>;

export function isLive(status: Status): status is Live {
	return status === "starting" || status === "running" || status === "idle";
}

export interface Actor {
	id: ActorId;
	name: string;
	session: string;
	place: Place;
	pane: string;
	supervision: Supervision;
	status: Status;
}

/** An actor as `list` shows it, with how many processes its pi started that still run. */
export interface Listed extends Actor {
	processes: number;
}
