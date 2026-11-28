import path from "node:path";

/** The pane this pi runs in, as the daemon's terminal adapters name it, if it runs in one they know. */
export function paneOf(env: NodeJS.ProcessEnv): string | undefined {
	if (env.REX_BLOCK) return `rex:${env.REX_BLOCK}`;
	if (env.NVIM) return `nvim:${env.NVIM}`;
	return undefined;
}

/**
 * The name this pi says hello with: its session name, or `<cwd basename>-<last 8 characters of the id>` when it has
 * none. A name has no whitespace, so it reads as one word in commands and message tags.
 */
export function actorName(sessionName: string | undefined, cwd: string, id: string): string {
	const name = sessionName?.trim().split(/\s+/).join("-");
	return name || `${path.basename(cwd)}-${id.slice(-8)}`;
}
