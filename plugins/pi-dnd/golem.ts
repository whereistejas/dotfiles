import { parseSpan } from "./span.ts";
import type { Golem, Supervision } from "./wire.ts";

/** The levels a model may be given after a `:`, as the daemon reads them. */
const THINKING = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/** The golem this supervision makes of the actor, if it does. */
export function golemOf(supervision: Supervision): Golem | undefined {
	return typeof supervision === "object" && "golem" in supervision ? supervision.golem : undefined;
}

/** How long a run of the golem may last, in milliseconds. */
export function timeoutMs(golem: Golem): number {
	return parseSpan(golem.timeout) * 1000;
}

/** A model's provider and id, the way pi's registry finds it. */
export interface ModelRef {
	provider: string;
	id: string;
}

/** `provider/id[:thinking]` as its provider and id. Ids hold `/` and `:` too, so only a suffix that names a level is one. */
export function lockedModel(model: string): ModelRef {
	const slash = model.indexOf("/");
	const rest = model.slice(slash + 1);
	const colon = rest.lastIndexOf(":");
	const id = colon >= 0 && THINKING.includes(rest.slice(colon + 1)) ? rest.slice(0, colon) : rest;
	return { provider: model.slice(0, slash), id };
}

/** Whether `model` is the one the golem is locked to; its thinking level may change. */
export function holdsModel(locked: string, model: ModelRef): boolean {
	const { provider, id } = lockedModel(locked);
	return model.provider === provider && model.id === id;
}
