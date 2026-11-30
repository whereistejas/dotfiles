import { readdirSync } from "node:fs";
import { tmpdir, userInfo } from "node:os";
import { join, relative } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

export type LspSymbol = {
	name: string;
	kind: string;
	container?: string;
	file: string;
	line?: number;
	col?: number;
};

export type SymbolRequest = {
	id: string;
	cwd: string;
	query: string;
};

type SymbolReply = { done: boolean; clients?: number; symbols?: unknown };

/** Calls a function of `nvim.lua` in the user's Neovim; undefined when that fails. */
export type NvimCall = (fn: string, args: object, signal: AbortSignal) => Promise<SymbolReply | undefined>;

/** A `[@<scope>]@@<query>` token: `scope` names the actor whose folder to search. */
export type SymbolQuery = { scope?: string; query: string };

const POLL_MS = 30;
const QUERY_TIMEOUT_MS = 3_000;

/** The `[@<scope>]@@<query>` token ending at the cursor. */
export function extractSymbolQuery(textBeforeCursor: string): SymbolQuery | undefined {
	const match = textBeforeCursor.match(/(?:^|\s)(?:@([^\s@]+))?@@(\S*)$/);
	if (!match) {
		return undefined;
	}
	const [, scope, query = ""] = match;
	return scope === undefined ? { query } : { scope, query };
}

export function symbolRow(symbol: LspSymbol, cwd: string): { tag: string; detail: string; value: string } {
	const file = relative(cwd, symbol.file);
	const name = symbol.container ? `${symbol.container}.${symbol.name}` : symbol.name;
	const line = symbol.line === undefined ? file : `${file}:${symbol.line}`;
	const column = symbol.col === undefined ? line : `${line}:${symbol.col}`;
	return {
		tag: name,
		detail: `${symbol.kind.toLowerCase()} ${line}`,
		value: `${column} (${name})`,
	};
}

/** The folder whose subfolders hold each Neovim's `stdpath("run")`: `$TMPDIR/nvim.$USER`. */
export function nvimRunDir(): string {
	return join(tmpdir(), `nvim.${userInfo().username}`);
}

// A Neovim that crashed leaves its socket behind.
function isAlive(pid: number): boolean {
	try {
		process.kill(pid, 0);
		return true;
	} catch (error) {
		return (error as NodeJS.ErrnoException).code === "EPERM";
	}
}

/**
 * The socket each running Neovim started on its own, its `v:servername` `<run>/<dir>/nvim.<pid>.0`,
 * with `nvim` (`$NVIM`) first when it is set.
 */
export function nvimServers(nvim: string | undefined, run = nvimRunDir(), alive = isAlive): string[] {
	let own: string[];
	try {
		own = readdirSync(run).flatMap((dir) => {
			try {
				return readdirSync(join(run, dir))
					.filter((file) => {
						const pid = file.match(/^nvim\.(\d+)\.0$/)?.[1];
						return pid !== undefined && alive(Number(pid));
					})
					.map((file) => join(run, dir, file));
			} catch {
				return [];
			}
		});
	} catch {
		own = [];
	}
	own.sort();
	return nvim ? [nvim, ...own.filter((socket) => socket !== nvim)] : own;
}

/** The symbols of every session with a client for `request.cwd`; undefined when none has one. */
export async function sessionSymbols(calls: NvimCall[], request: SymbolRequest, signal: AbortSignal): Promise<LspSymbol[] | undefined> {
	const answers = await Promise.all(calls.map((call) => querySymbols(call, request, signal)));
	const answered = answers.filter((symbols) => symbols !== undefined);
	return answered.length > 0 ? unique(answered.flat()) : undefined;
}

// Neovim answers `--remote-expr` synchronously, so the LSP request is started by the
// first call and collected by later ones instead of blocking the editor while it runs.
// Undefined when Neovim fails or has no client for `request.cwd`.
export async function querySymbols(call: NvimCall, request: SymbolRequest, signal: AbortSignal): Promise<LspSymbol[] | undefined> {
	const deadline = Date.now() + QUERY_TIMEOUT_MS;
	while (!signal.aborted && Date.now() < deadline) {
		const reply = await call("symbols", request, signal).catch(() => undefined);
		if (!reply) {
			return undefined;
		}
		if (reply.done) {
			if (!reply.clients) {
				return undefined;
			}
			return Array.isArray(reply.symbols) ? unique(reply.symbols) : [];
		}
		await sleep(POLL_MS, undefined, { signal }).catch(() => undefined);
	}
	return undefined;
}

function unique(symbols: LspSymbol[]): LspSymbol[] {
	const seen = new Set<string>();
	return symbols.filter((symbol) => {
		const key = `${symbol.file}:${symbol.line}:${symbol.col}:${symbol.name}`;
		if (seen.has(key)) {
			return false;
		}
		seen.add(key);
		return true;
	});
}

export type Fetch<T> = (key: string, signal: AbortSignal) => Promise<T | undefined>;

/** Caches fetches per key for `ttlMs` and shares one in flight; failed fetches are retried on the next call. */
export function createCache<T>(fetch: Fetch<T>, ttlMs: number): Fetch<T> {
	const cache = new Map<string, { value: T; fetchedAt: number }>();
	const inflight = new Map<string, Promise<T | undefined>>();
	return async (key, signal) => {
		const hit = cache.get(key);
		if (hit && Date.now() - hit.fetchedAt < ttlMs) {
			return hit.value;
		}

		let pending = inflight.get(key);
		if (!pending) {
			pending = fetch(key, signal).finally(() => inflight.delete(key));
			inflight.set(key, pending);
		}
		const value = await pending;
		if (value !== undefined) {
			cache.set(key, { value, fetchedAt: Date.now() });
		}
		return value;
	};
}
