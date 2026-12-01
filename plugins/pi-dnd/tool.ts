import path from "node:path";

import { parseSpan } from "./span.ts";
import { type Actor, type ActorCommand, type Caps, type GolemTiming, type ListFilter, type Outgoing, supervisorOf, type Response } from "./wire.ts";

export const TOOL_NAME = "dnd";

export const ACTIONS = ["spawn", "golem", "adopt", "free", "resume", "send", "peek", "list", "close"] as const;

export interface DndParams {
	action: (typeof ACTIONS)[number];
	name?: string;
	target?: string;
	task?: string;
	message?: string;
	when_busy?: "steer" | "queue";
	fresh?: boolean;
	write?: boolean;
	model?: string;
	every?: string;
	timeout?: string;
	until?: string;
	force_push?: boolean;
	subagents?: boolean;
	tools?: string[];
	cwd?: string;
	status?: ListFilter["status"];
	under?: string;
}

/** What a tool call needs from the session it runs in. */
export interface Here {
	cwd: string;
	/** The names of every tool pi has, which a `tools` cap must pick from. */
	tools: string[];
	/** Writes a fork of this session for a goblin and returns its file. */
	fork: () => string;
	messageId: () => string;
}

export function toCommand(params: DndParams, here: Here): ActorCommand {
	const { action } = params;
	const need = (field: "name" | "target" | "task" | "message"): string => {
		const value = params[field]?.trim();
		if (!value) throw new Error(`${action} needs a ${field}`);
		return value;
	};
	const outgoing = (text: string): Outgoing => ({ id: here.messageId(), text, when_busy: params.when_busy ?? "steer" });

	switch (action) {
		case "spawn": {
			const name = need("name");
			const task = outgoing(need("task"));
			const granted = caps(params, here.tools);
			const context = params.fresh ? "fresh" : { fork: here.fork() };
			const folder = params.write ? { new_workspace: { from: here.cwd } } : { borrow: here.cwd };
			return { spawn: { name, context, folder, ...(params.model ? { model: params.model } : {}), task, caps: granted } };
		}
		case "golem": {
			const name = need("name");
			const task = need("task");
			const model = params.model?.trim();
			if (!model) throw new Error("golem needs a model: this session has none, so name one");
			return { golem: { name, task, model, ...timing(params) } };
		}
		case "adopt":
			return { adopt: { actor: need("target"), caps: caps(params, here.tools) } };
		case "send": {
			const to = need("target");
			return { send: { to, message: outgoing(need("message")) } };
		}
		case "list":
			return { list: listFilter(params, here.cwd) };
		case "free":
			return { free: need("target") };
		case "resume":
			return { resume: need("target") };
		case "peek":
			return { peek: need("target") };
		case "close":
			return { close: need("target") };
	}
}

/** The filters given, blank ones dropped and a relative folder taken from `cwd`. */
export function listFilter({ cwd, name, status, under }: ListFilter, here: string): ListFilter {
	const given = (value: string | undefined) => value?.trim() || undefined;
	const folder = given(cwd);
	const filter = { cwd: folder && path.resolve(here, folder), name: given(name), status, under: given(under) };
	return Object.fromEntries(Object.entries(filter).filter(([, value]) => value !== undefined)) as ListFilter;
}

/** The spans given for a golem, trimmed; the daemon defaults the rest. The daemon drops a connection that sends a span it can't read, so each is checked here. */
function timing(params: DndParams): GolemTiming {
	const given: GolemTiming = {};
	for (const field of ["every", "timeout", "until"] as const) {
		const span = params[field]?.trim();
		if (!span) continue;
		try {
			parseSpan(span);
		} catch (error) {
			throw new Error(`${field}: ${(error as Error).message}`);
		}
		given[field] = span;
	}
	return given;
}

/** The caps given. The cap check compares tool names exactly, so a name pi doesn't have, which would leave the goblin refused every call, fails here, with the name it likely meant. */
function caps(params: DndParams, known: string[]): Caps {
	const unknown = (params.tools ?? []).filter((tool) => !known.includes(tool));
	if (unknown.length > 0) throw new Error(unknown.map((tool) => unknownTool(tool, known)).join("\n"));

	return {
		force_push: params.force_push ?? false,
		subagents: params.subagents ?? false,
		tools: params.tools ? { only: params.tools } : "all",
	};
}

function unknownTool(tool: string, known: string[]): string {
	const close = known.find((name) => name.toLowerCase() === tool.toLowerCase());
	return close ? `unknown tool \`${tool}\`; did you mean \`${close}\`?` : `unknown tool \`${tool}\`. Known tools: ${known.join(", ")}`;
}

/** The daemon's answer as the tool's result. A refusal fails the call. */
export function describe(response: Response, action: DndParams["action"]): string {
	if (response === "done") return "Done.";
	if ("refused" in response) throw new Error(`dnd refused: ${response.refused}`);
	if ("spawned" in response && action === "golem") {
		return `Made golem ${response.spawned}. Each run of it shows in the transcript as a tick but never reaches you; peek at it for what it found.`;
	}
	if ("spawned" in response) return `Spawned ${response.spawned}. Its reports arrive here as messages; don't wait for them.`;
	if ("progress" in response) return response.progress;
	if (response.actors.length === 0) return "No actors.";

	const names = new Map(response.actors.map((actor) => [actor.id, actor.name]));
	return response.actors.map((actor) => listing(actor, names)).join("\n");
}

function listing(actor: Actor, names: Map<string, string>): string {
	const status =
		typeof actor.status === "string"
			? actor.status
			: `dead (${actor.status.dead.code === null ? "killed" : `exit ${actor.status.dead.code}`})`;
	const parent = supervisorOf(actor.supervision);
	const kind = typeof actor.supervision === "object" && "golem" in actor.supervision ? "golem" : "goblin";
	const supervision = parent === undefined ? "free" : `${kind} of ${names.get(parent) ?? parent}`;
	const place = "borrowed" in actor.place ? actor.place.borrowed : `${actor.place.owned.dir} (workspace of ${actor.place.owned.source})`;
	return `${actor.name} ${actor.id}  ${status}  ${supervision}  ${place}  ${actor.pane}`;
}
