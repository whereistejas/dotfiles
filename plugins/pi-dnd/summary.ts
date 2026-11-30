import fs from "node:fs";

const NEWLINE = 0x0a;

/**
 * What a session is doing in a few words: its latest `window-title` summary (`plugins/pi-window-title/`), or else its
 * latest name. Read from the end of the session file back only as far as needed.
 */
export function summaryOf(file: string, chunk = 64 * 1024): string | undefined {
	const fd = fs.openSync(file, "r");
	try {
		let name: string | undefined;
		let end = fs.fstatSync(fd).size;
		let partial = Buffer.alloc(0);
		while (end > 0) {
			const start = Math.max(0, end - chunk);
			const read = Buffer.alloc(end - start);
			fs.readSync(fd, read, 0, read.length, start);
			const lines = split(Buffer.concat([read, partial]));
			partial = start > 0 ? (lines.shift() ?? Buffer.alloc(0)) : Buffer.alloc(0);
			end = start;

			for (const line of lines.reverse()) {
				const entry = parse(line);
				if (entry?.type === "custom" && entry.customType === "window-title" && typeof entry.data?.summary === "string") return entry.data.summary;
				if (name === undefined && entry?.type === "session_info" && typeof entry.name === "string") name = entry.name;
			}
		}
		return name;
	} finally {
		fs.closeSync(fd);
	}
}

/** The lines in `bytes`, the first one possibly the end of a line that started before them. */
function split(bytes: Buffer): Buffer[] {
	const lines: Buffer[] = [];
	let from = 0;
	for (let at = bytes.indexOf(NEWLINE); at >= 0; at = bytes.indexOf(NEWLINE, from)) {
		lines.push(bytes.subarray(from, at));
		from = at + 1;
	}
	lines.push(bytes.subarray(from));
	return lines;
}

type Entry = { type?: unknown; customType?: unknown; name?: unknown; data?: { summary?: unknown } };

function parse(line: Buffer): Entry | undefined {
	try {
		return JSON.parse(line.toString("utf8")) as Entry;
	} catch {
		return undefined;
	}
}
