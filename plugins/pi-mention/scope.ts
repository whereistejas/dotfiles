import { existsSync, readFileSync } from "node:fs";
import { isAbsolute, join, relative, resolve } from "node:path";

import { type LspSymbol, createCache } from "./lsp.ts";

/** Runs a command in `cwd`; its stdout, or undefined when it fails. */
export type Exec = (command: string, args: string[], cwd: string) => Promise<string | undefined>;

/** Symbols matching `query` from the clients whose workspace overlaps `dir`; undefined when none has one. */
export type Lsp = (dir: string, query: string, signal: AbortSignal) => Promise<LspSymbol[] | undefined>;

/** Looks symbols up in `scope`: the cwd, or a goblin's workspace of the cwd's repo. */
export type WorkspaceSymbols = (scope: string, query: string, signal: AbortSignal) => Promise<LspSymbol[] | undefined>;

/** The cwd's root, and the tags of the files a goblin's working copy changed against the cwd's. */
type Changes = { root: string; tags: LspSymbol[] };

// Data and prose files would bury the code symbols LSP would have given.
const CTAGS = ["--languages=-JSON,-Markdown,-Yaml", "--output-format=json", "--fields=-P+nKs", "-f", "-"];

/** The tags of ctags' JSON output, with their paths resolved against `dir`, where it ran. */
export function parseTags(stdout: string, dir: string): LspSymbol[] {
	return stdout.split("\n").flatMap((line) => {
		let tag: { _type?: string; name?: string; path?: string; line?: number; kind?: string; scope?: string };
		try {
			tag = JSON.parse(line);
		} catch {
			return [];
		}
		if (tag._type !== "tag" || !tag.name || !tag.path) {
			return [];
		}
		const symbol: LspSymbol = { name: tag.name, kind: tag.kind ?? "Unknown", file: resolve(dir, tag.path), line: tag.line };
		return [tag.scope ? { ...symbol, container: tag.scope } : symbol];
	});
}

// A goblin's working copy goes stale when its Orc rewrites its commits, and updating it
// would rewrite the goblin's files, so read its last recorded state instead.
async function jj(exec: Exec, args: string[], cwd: string): Promise<string | undefined> {
	return (await exec("jj", args, cwd)) ?? exec("jj", ["--ignore-working-copy", ...args], cwd);
}

function lines(stdout: string): string[] {
	return stdout.split("\n").filter(Boolean);
}

function sameOnDisk(a: string, b: string): boolean {
	try {
		return readFileSync(a).equals(readFileSync(b));
	} catch {
		return false;
	}
}

function matching(tags: LspSymbol[], query: string): LspSymbol[] {
	const q = query.toLowerCase();
	return tags.filter((tag) => tag.name.toLowerCase().includes(q));
}

async function tagsOf(exec: Exec, dir: string, paths: string[]): Promise<LspSymbol[]> {
	const existing = paths.filter((path) => existsSync(join(dir, path)));
	if (existing.length === 0) {
		return [];
	}
	const stdout = await exec("ctags", [...CTAGS, ...existing], dir);
	return stdout === undefined ? [] : parseTags(stdout, dir);
}

/**
 * Tries the LSP clients rooted in `scope` first. Without one, a goblin's workspace takes
 * the cwd's clients' symbols for the files it left alone and ctags for the files it
 * changed; with no client at all, ctags covers the whole of `scope`.
 */
export function createWorkspaceSymbols(exec: Exec, lsp: Lsp, cwd: string, ttlMs: number): WorkspaceSymbols {
	const changes = createCache<Changes>(async (scope) => {
		const [root, commit] = await Promise.all([
			exec("jj", ["root", "--ignore-working-copy"], cwd),
			exec("jj", ["log", "--no-graph", "-r", "@", "-T", "commit_id"], cwd),
		]);
		const diff = root && commit ? await jj(exec, ["diff", "--name-only", "--from", commit.trim(), "--to", "@"], scope) : undefined;
		if (!root || diff === undefined) {
			return undefined;
		}
		return { root: root.trim(), tags: await tagsOf(exec, scope, lines(diff)) };
	}, ttlMs);

	const everything = createCache<LspSymbol[]>(async (scope) => {
		const files = await jj(exec, ["file", "list"], scope);
		return tagsOf(exec, scope, files === undefined ? [] : lines(files));
	}, ttlMs);

	return async (scope, query, signal) => {
		const own = await lsp(scope, query, signal);
		if (own) {
			return own;
		}

		const main = scope === cwd ? undefined : await lsp(cwd, query, signal);
		const changed = main && (await changes(scope, signal));
		if (main && changed) {
			// Compares the bytes, as a stale goblin working copy can differ from what jj recorded.
			const untouched = main.flatMap((symbol) => {
				const path = relative(changed.root, symbol.file);
				const moved = join(scope, path);
				return path.startsWith("..") || isAbsolute(path) || !sameOnDisk(symbol.file, moved) ? [] : [{ ...symbol, file: moved }];
			});
			return [...matching(changed.tags, query), ...untouched];
		}

		return matching((await everything(scope, signal)) ?? [], query);
	};
}
