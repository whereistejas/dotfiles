/** The pane this pi runs in, as the daemon's terminal adapters name it, if it runs in one they know. */
export function paneOf(env: NodeJS.ProcessEnv): string | undefined {
	throw new Error("todo");
}

/**
 * The name this pi says hello with: its session name, or `<cwd basename>-<last 8 characters of the id>` when it has
 * none. A name has no whitespace, so it reads as one word in commands and message tags.
 */
export function actorName(sessionName: string | undefined, cwd: string, id: string): string {
	throw new Error("todo");
}
