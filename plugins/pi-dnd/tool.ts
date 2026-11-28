import type { ActorCommand, Response } from "./wire.ts";

export const TOOL_NAME = "dnd";

export const ACTIONS = ["spawn", "adopt", "free", "resume", "send", "peek", "list", "close"] as const;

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
	force_push?: boolean;
	subagents?: boolean;
	tools?: string[];
}

/** What a tool call needs from the session it runs in. */
export interface Here {
	cwd: string;
	/** Writes a fork of this session for a goblin and returns its file. */
	fork: () => string;
	messageId: () => string;
}

export function toCommand(params: DndParams, here: Here): ActorCommand {
	throw new Error("todo");
}

/** The daemon's answer as the tool's result. A refusal fails the call. */
export function describe(response: Response): string {
	throw new Error("todo");
}
