/**
 * What a session is doing in a few words: its latest `window-title` summary (`plugins/pi-window-title/`), or else its
 * latest name. Read from the end of the session file back only as far as needed.
 */
export function summaryOf(file: string, chunk = 64 * 1024): string | undefined {
	throw new Error("todo");
}
