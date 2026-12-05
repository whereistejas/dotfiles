import fs from "node:fs";
import os from "node:os";
import path from "node:path";

import { TOOL_NAME } from "./tool.ts";
import type { Supervision } from "./wire.ts";

export interface PolicyContext {
	cwd: string;
	/** Directories a worker may write to. */
	writeRoots: string[];
	/** Tools that only read, besides the built-in read tools. */
	readOnlyTools: Set<string>;
	/** Allows `git push`/`jj git push` and GitLab/GitHub CLI writes. Every other remote write stays blocked. */
	allowRemote?: boolean;
}

/** pi's read tools, which it doesn't mark read-only. */
const READ_ONLY_TOOLS = ["read", "grep", "find", "ls", "ffgrep", "fffind", "tool_search"];
const READ_TOOLS = new Set([...READ_ONLY_TOOLS, "codemode"]);
const WRITE_TOOLS = new Set(["write", "edit"]);

const REMOTE_SHELLS = new Set(["ssh", "scp", "sftp", "mosh", "telnet", "ftp", "nc", "ncat", "socat", "sudo", "doas"]);
const PATH_WRITERS = new Set(["rm", "rmdir", "mv", "mkdir", "touch", "chmod", "chown", "tee", "truncate", "trash", "unlink"]);
const COPIERS = new Set(["cp", "ln", "install"]);
const WRAPPERS = new Set(["env", "command", "exec", "nohup", "time", "nice", "xargs", "builtin"]);
const SHELLS = new Set(["bash", "sh", "zsh", "dash", "fish"]);
const GIT_READ = new Set([
	"status", "log", "diff", "show", "blame", "rev-parse", "ls-files", "ls-tree", "grep", "describe", "cat-file",
	"shortlog", "fetch", "rev-list", "merge-base", "name-rev", "reflog", "help", "version",
]);
const SKILL_CLI_READ = new Set(["read", "search", "fetch", "checkout-info", "list", "find", "info", "structure", "read-lines", "help"]);
const SKILL_CLIS = new Set(["jira-cli", "gitlab-mr", "fetch-review-comments"]);
const GH_READ = new Set(["view", "list", "status", "diff", "checks", "browse", "search"]);
const KUBECTL_READ = new Set(["get", "describe", "logs", "explain", "api-resources", "api-versions", "version", "top", "cluster-info"]);
const GIT_VALUE_FLAGS = ["-C", "-c", "--git-dir", "--work-tree"];
const JJ_VALUE_FLAGS = ["-R", "--repository", "--at-op", "--at-operation", "--color", "--config", "--config-file"];
const AWS_READ_OP = /^(describe|list|get|head|search|lookup|scan|query|batch-get|filter|validate|help|wait|select)/;

/** Runs a program to completion: its exit code and what it printed on stdout and stderr. */
export type Runner = (program: string, args: string[], cwd: string) => Promise<{ code: number; output: string }>;

/** Folders a goblin may always write to, besides jj working copies. */
export const TEMP_ROOTS = ["/tmp", "/private/tmp", fs.realpathSync(os.tmpdir())];

/**
 * Why a tool call must be blocked under `supervision`, if it must. A free actor runs under no policy. A supervised one
 * works under the base policy, which allows committing, pushing and MR writes, and writing only inside jj working
 * copies and temporary folders, and gets only what its effective caps add. A golem works under a policy of its own,
 * which no caps widen: read-only tools, bash held to read-only commands, and of `dnd` only `peek` and `list`.
 */
export async function blockReason(
	supervision: Supervision,
	toolName: string,
	input: Record<string, unknown>,
	ctx: PolicyContext,
	run: Runner,
): Promise<string | undefined> {
	if (supervision === "free") return undefined;
	if ("golem" in supervision) return golemBlock(toolName, input, ctx.readOnlyTools);
	const { caps } = supervision.supervised;

	if (caps.tools !== "all" && !caps.tools.only.includes(toolName)) {
		return `the tool ${toolName} isn't among this goblin's tools (${caps.tools.only.join(", ") || "none"})`;
	}
	if (toolName === TOOL_NAME) {
		const action = String(input.action ?? "");
		return (action === "spawn" || action === "adopt") && !caps.subagents
			? `dnd ${action} needs the subagents cap`
			: undefined;
	}

	const base = checkToolCall(toolName, input, { ...ctx, allowRemote: true });
	if (base || toolName !== "bash" || caps.force_push) return base;
	return forcedPush(String(input.command ?? ""), ctx.cwd, run);
}

const GOLEM_DND_ACTIONS = new Set(["peek", "list"]);

/**
 * The tools a golem keeps: the ones pi marks read-only, pi's own read tools, `bash`, which its policy holds to
 * read-only commands, and `dnd`, which it holds to `peek` and `list`.
 */
export function golemTools(tools: { name: string; annotations?: { readOnlyHint?: boolean } }[]): string[] {
	const kept = tools.filter((tool) => READ_ONLY_TOOLS.includes(tool.name) || tool.name === "bash" || tool.annotations?.readOnlyHint);
	return [...kept.map((tool) => tool.name), TOOL_NAME];
}

function golemBlock(toolName: string, input: Record<string, unknown>, readOnlyTools: Set<string>): string | undefined {
	if (toolName === TOOL_NAME) {
		const action = String(input.action ?? "");
		return GOLEM_DND_ACTIONS.has(action) ? undefined : `a golem may only peek and list with dnd, not ${action ? `dnd ${action}` : "act"}`;
	}
	if (toolName === "bash") return golemBash(String(input.command ?? ""));
	return READ_ONLY_TOOLS.includes(toolName) || readOnlyTools.has(toolName) ? undefined : `${toolName} isn't read-only`;
}

/** Programs a golem runs as they come: they only read, and print what they find. Some get their writing flags barred below. */
const GOLEM_READERS = new Set([
	"cat", "head", "tail", "wc", "grep", "rg", "jq", "cut", "tr", "column", "sort", "uniq", "find", "fd", "diff", "ls",
	"echo", "printf", "date", "sleep", "true", "false", "test", "[", "pwd", "cd", "basename", "dirname", "realpath", "which",
]);
/** The flags that make a reader write a file or run another program. */
const GOLEM_BARRED_FLAGS: Record<string, RegExp> = {
	sort: /^(-[^-]*o|--output)/,
	find: /^-(delete|exec|execdir|ok|okdir|fprint|fprint0|fprintf|fls)$/,
	fd: /^(-[^-]*[xX]|--exec)/,
	rg: /^--pre/,
	curl: /^(-[^-]*[oODc]|--(output|remote-name|dump-header|cookie-jar|trace|stderr|libcurl))/,
	git: /^(-c|--config-env|--output|--exec-path|-O|--open-files-in-pager)/,
	jj: /^(--config|--tool)/,
};
/** Programs that reach a remote service or a repo; `checkProgram` (or the jj check here) keeps them to reads. */
const GOLEM_REMOTES = new Set(["git", "jj", "gh", "glab", "curl", "kubectl", "aws", ...SKILL_CLIS]);
/** A goblin's git reads, but for `reflog`, whose `expire` and `delete` drop history. */
const GOLEM_GIT_READ = new Set([...GIT_READ].filter((sub) => sub !== "reflog"));
const JJ_READ = new Set(["log", "show", "diff", "status", "st", "evolog", "interdiff", "root", "help", "version"]);
/** jj's command groups, with the subcommands of each that only read; `git fetch` only brings the remote's state in. */
const JJ_READ_GROUPS: Record<string, Set<string>> = {
	op: new Set(["log", "show", "diff"]),
	bookmark: new Set(["list", "l"]),
	tag: new Set(["list", "l"]),
	file: new Set(["show", "list", "annotate"]),
	config: new Set(["get", "list", "path"]),
	workspace: new Set(["list", "root"]),
	git: new Set(["fetch"]),
};
const ASSIGNMENT = /^[A-Za-z_][A-Za-z0-9_]*=/;

/**
 * Why a golem may not run a shell command, if it may not. Unlike a goblin's policy this is an allowlist: every program
 * must be a known reader, or a known remote or repo tool used only to read; nothing may go into a file but
 * `/dev/null`; and what it can't vet (command substitution, programs given by path, environment set for a command)
 * is barred.
 */
function golemBash(command: string): string | undefined {
	const segments = golemSegments(command.replace(/\d*[<>]&(\d+|-)/g, ""));
	if (segments === undefined) return "a golem runs no command substitution";

	for (const segment of segments) {
		// A quoted redirect target blanks to "" too, which no allowed target matches.
		const unquoted = segment.replace(/'[^']*'|"(?:[^"\\]|\\.)*"/g, '""');
		for (const [, target] of unquoted.matchAll(/>>?\s*([^\s<>]*)/g)) {
			if (!["/dev/null", "/dev/stdout", "/dev/stderr"].includes(target)) {
				return `\`${segment}\`: redirects into ${target || "a file"}, and a golem writes nothing`;
			}
		}

		const tokens = tokenize(segment);
		const words = unwrap(tokens);
		if (words.length === 0) continue;
		if (tokens.slice(0, tokens.indexOf(words[0])).some((word) => ASSIGNMENT.test(word))) {
			return `\`${segment}\`: a golem sets no environment for a command`;
		}

		const reason = golemProgram(words[0], words.slice(1));
		if (reason) return `\`${segment}\`: ${reason}`;
	}
	return undefined;
}

function golemProgram(program: string, args: string[]): string | undefined {
	if (program.includes("/")) return `${program} is given by path, and a golem runs only the programs it knows`;
	if (SHELLS.has(program)) {
		const script = args[args.indexOf("-c") + 1];
		return args.includes("-c") && script !== undefined ? golemBash(script) : `${program} runs a script a golem can't vet`;
	}
	if (!GOLEM_READERS.has(program) && !GOLEM_REMOTES.has(program)) return `${program} isn't among the read-only programs a golem runs`;

	const barred = args.find((arg) => GOLEM_BARRED_FLAGS[program]?.test(arg));
	if (barred) return `${program} ${barred} writes a file or runs another program`;
	if (program === "uniq" && args.filter((arg) => !arg.startsWith("-")).length > 1) return "uniq writes its second operand";
	switch (program) {
		case "jj": {
			const [sub, sub2] = afterOptions(args, JJ_VALUE_FLAGS);
			const reads = sub !== undefined && (JJ_READ.has(sub) || JJ_READ_GROUPS[sub]?.has(sub2 ?? ""));
			return reads ? undefined : `jj ${[sub, sub2].filter(Boolean).join(" ")} isn't a read`;
		}
		case "git": {
			const sub = subcommand(args, GIT_VALUE_FLAGS);
			return sub && GOLEM_GIT_READ.has(sub) ? undefined : `git ${sub ?? ""} isn't a read`;
		}
		case "gh":
		case "glab": {
			const [noun, verb] = afterOptions(args, ["-R", "--repo"]);
			if (noun === "auth" && verb !== "status") return `${program} auth ${verb ?? ""} logs in or out, or prints a token`;
		}
	}
	return GOLEM_REMOTES.has(program) ? checkProgram(program, args, "/", [], false) : undefined;
}

/**
 * The simple commands in a shell command line, split on its control operators and parentheses outside quotes, or
 * `undefined` when it substitutes a command (`$(...)` or backticks) outside single quotes.
 */
function golemSegments(command: string): string[] | undefined {
	const segments: string[] = [];
	let current = "";
	let quote: "'" | '"' | undefined;

	for (let i = 0; i < command.length; i++) {
		const char = command[i];
		if (quote !== "'" && (char === "`" || (char === "$" && command[i + 1] === "("))) return undefined;
		if (quote) {
			if (char === quote) quote = undefined;
			current += char;
		} else if (char === "'" || char === '"') {
			quote = char;
			current += char;
		} else if (";&|()\n".includes(char)) {
			segments.push(current);
			current = "";
		} else {
			current += char;
		}
	}
	segments.push(current);

	return segments.map((segment) => segment.trim()).filter(Boolean);
}

/**
 * Why a shell command force-pushes, if it does. It sees `git push` and `jj git push` as typed, in each segment of
 * the command and in the folder the `cd`s before it lead to; a push behind an alias or a script goes unseen.
 */
async function forcedPush(command: string, cwd: string, run: Runner): Promise<string | undefined> {
	for (const push of pushesIn(command, cwd)) {
		if (push.program === "git") {
			const forced = forcedGitPush(push.args);
			if (forced) return `\`${push.segment}\`: ${forced} needs the force_push cap`;
			continue;
		}

		if (push.cwd === undefined) return `\`${push.segment}\`: can't tell which folder this push runs in, to dry-run it`;
		let forced: string | undefined;
		try {
			forced = forcedJjPush(await run("jj", [...push.args, "--dry-run"], push.cwd));
		} catch (error) {
			forced = `its dry run failed (${error instanceof Error ? error.message : String(error)})`;
		}
		if (forced) return `\`${push.segment}\`: ${forced}, which needs the force_push cap`;
	}
	return undefined;
}

interface Push {
	program: "git" | "jj";
	/** The words after the program. */
	args: string[];
	/** Where it runs, unless a `cd` went somewhere the parser can't follow. */
	cwd: string | undefined;
	segment: string;
}

function pushesIn(command: string, start: string | undefined): Push[] {
	const pushes: Push[] = [];
	let cwd = start;
	for (const segment of splitSegments(command)) {
		const words = unwrap(tokenize(segment));
		if (words.length === 0) continue;
		const program = path.basename(words[0]);
		const args = words.slice(1);

		if (program === "cd") {
			const target = args[0] ?? os.homedir();
			cwd = cwd === undefined || /[$`*?]|^-$/.test(target.replace(/^\$HOME(?=$|\/)/, "")) ? undefined : resolvePath(target, cwd);
		} else if (SHELLS.has(program) && args.includes("-c") && args[args.indexOf("-c") + 1] !== undefined) {
			pushes.push(...pushesIn(args[args.indexOf("-c") + 1], cwd));
		} else if (program === "git" && subcommand(args, GIT_VALUE_FLAGS) === "push") {
			pushes.push({ program, args, cwd, segment: segment.trim() });
		} else if (program === "jj") {
			const [sub, sub2] = afterOptions(args, JJ_VALUE_FLAGS);
			if (sub === "git" && sub2 === "push") pushes.push({ program, args, cwd, segment: segment.trim() });
		}
	}
	return pushes;
}

/**
 * Why a `git push` with these arguments overwrites or deletes what the remote has, if it does. Like the rest of this
 * policy, it sees pushes only as typed, not behind aliases or scripts.
 */
export function forcedGitPush(args: string[]): string | undefined {
	for (const arg of args) {
		if (/^--force/.test(arg)) return arg;
		if (arg === "--mirror" || arg === "--delete" || arg === "--prune") return arg;
		if (/^-[^-]/.test(arg)) {
			for (const flag of arg.slice(1)) {
				// -o takes the rest of the word as its value.
				if (flag === "o") break;
				if (flag === "f" || flag === "d") return `-${flag}`;
			}
			continue;
		}
		if (arg.startsWith("+")) return `the forced refspec ${arg}`;
		if (arg.startsWith(":")) return `the deleting refspec ${arg}`;
	}
	return undefined;
}

/** What `jj git push` prints for each remote ref it would change, as of jj 0.47. */
const JJ_CHANGE = /^\s*(?:bookmark|tag): \S+ \[(.+)\]$/;
const JJ_SAFE_CHANGE = /^(add to |move forward from )/;
const JJ_HARMLESS = [/^Changes to push to /, /^Dry-run requested, not pushing\.$/, /^Nothing changed\.$/, /^Bookmark \S+ already matches /, /^(Warning|Hint): /, /^Creating bookmark /];

/**
 * Why a `jj git push`, by what its `--dry-run` printed, would move a remote bookmark sideways or backwards or delete
 * one, if it would. `jj git push` has no force flag: it always overwrites like `git push --force-with-lease`, so only
 * its dry run tells. Output it can't classify counts as forced.
 */
export function forcedJjPush(dryRun: { code: number; output: string }): string | undefined {
	const lines = dryRun.output.split("\n").filter((line) => line.trim() !== "");
	if (dryRun.code !== 0) return `its dry run failed (${lines[0] ?? `exit code ${dryRun.code}`})`;

	for (const line of lines) {
		const change = JJ_CHANGE.exec(line);
		if (change) {
			if (!JJ_SAFE_CHANGE.test(change[1])) return `it would ${change[1].replace(/ from .*| to .*/, "")} \`${line.trim()}\``;
			continue;
		}
		if (!JJ_HARMLESS.some((harmless) => harmless.test(line))) return `its dry run printed something unknown (\`${line.trim()}\`)`;
	}
	return undefined;
}

/** Returns a reason when the tool call must be blocked in a background worker. */
export function checkToolCall(
	toolName: string,
	input: Record<string, unknown>,
	ctx: PolicyContext,
): string | undefined {
	if (READ_TOOLS.has(toolName) || ctx.readOnlyTools.has(toolName)) return undefined;
	if (WRITE_TOOLS.has(toolName)) {
		const target = typeof input.path === "string" ? input.path : "";
		return writable(resolvePath(target, ctx.cwd), ctx.writeRoots)
			? undefined
			: `writing ${target} is outside every jj repo, so jj can't undo it`;
	}
	if (toolName === "bash") return checkBash(String(input.command ?? ""), ctx);
	return `tool "${toolName}" isn't known to be read-only`;
}

export function checkBash(command: string, ctx: PolicyContext): string | undefined {
	let cwd = ctx.cwd;
	for (const segment of splitSegments(command)) {
		const redirect = checkRedirects(segment, cwd, ctx.writeRoots);
		if (redirect) return redirect;
		const words = unwrap(tokenize(segment));
		if (words.length === 0) continue;
		const program = path.basename(words[0]);
		const args = words.slice(1);
		if (program === "cd") {
			cwd = resolvePath(args[0] ?? os.homedir(), cwd);
			continue;
		}
		if (SHELLS.has(program)) {
			const script = args[args.indexOf("-c") + 1];
			if (args.includes("-c") && script !== undefined) {
				const inner = checkBash(script, { ...ctx, cwd });
				if (inner) return inner;
			}
			continue;
		}
		const reason = checkProgram(program, args, cwd, ctx.writeRoots, ctx.allowRemote ?? false);
		if (reason) return `\`${segment.trim()}\`: ${reason}`;
	}
	return undefined;
}

function checkProgram(program: string, args: string[], cwd: string, roots: string[], allowRemote: boolean): string | undefined {
	if (REMOTE_SHELLS.has(program)) return `${program} reaches outside this machine or escalates privileges`;
	if (PATH_WRITERS.has(program)) {
		const outside = args.filter((a) => !a.startsWith("-")).find((a) => !writable(resolvePath(a, cwd), roots));
		return outside ? `writes ${outside}, outside every jj repo` : undefined;
	}
	if (COPIERS.has(program)) {
		const dest = flagValue(args, ["-t", "--target-directory"]) ?? args.filter((a) => !a.startsWith("-")).at(-1);
		return dest && !writable(resolvePath(dest, cwd), roots) ? `writes ${dest}, outside every jj repo` : undefined;
	}
	if (program === "dd") {
		const of = args.find((a) => a.startsWith("of="))?.slice(3);
		return of && !writable(resolvePath(of, cwd), roots) ? `writes ${of}, outside every jj repo` : undefined;
	}
	switch (program) {
		case "rsync":
			return args.some((a) => !a.startsWith("-") && /^[^/]*:/.test(a)) ? "rsync to a remote host" : undefined;
		case "git": {
			const sub = subcommand(args, GIT_VALUE_FLAGS);
			if (sub === "remote" || sub === "branch" || sub === "tag" || sub === "config") {
				return args.length <= 2 || args.includes("-v") || args.includes("--list") || args.includes("-l") || args.includes("--get")
					? undefined
					: `git ${sub} changes aren't jj-recoverable; use jj`;
			}
			if (sub === "push" && allowRemote) return undefined;
			return sub && GIT_READ.has(sub) ? undefined : `git ${sub ?? ""} isn't a read; use jj (and never push)`;
		}
		case "jj": {
			const rest = afterOptions(args, JJ_VALUE_FLAGS);
			const [sub, sub2] = rest;
			if (sub === "git" && sub2 === "push" && allowRemote) return undefined;
			if (sub === "git" && (sub2 === "push" || sub2 === "remote")) return `jj git ${sub2} writes to or changes a remote`;
			if (sub === "util" && sub2 === "gc") return "jj util gc can't be undone";
			if (sub === "op" && sub2 === "abandon") return "jj op abandon can't be undone";
			return undefined;
		}
		case "curl": {
			if (args.some((a) => /^(-d|--data(-raw|-binary|-urlencode)?|-F|--form|-T|--upload-file|--json)(=|$)/.test(a) || /^-d./.test(a))) {
				return "curl sends a request body";
			}
			const method = flagValue(args, ["-X", "--request"]);
			return method && !/^(GET|HEAD)$/i.test(method) ? `curl ${method} request` : undefined;
		}
		case "wget": {
			if (args.some((a) => /^--(post-data|post-file|body-data|body-file)/.test(a))) return "wget sends a request body";
			const method = flagValue(args, ["--method"]);
			return method && !/^(GET|HEAD)$/i.test(method) ? `wget ${method} request` : undefined;
		}
		case "http":
		case "https":
		case "xh": {
			const method = args.find((a) => !a.startsWith("-"));
			return method && /^(GET|HEAD)$/i.test(method) ? undefined : `${program} without an explicit GET`;
		}
		case "aws": {
			const [service, op] = afterOptions(args, ["--profile", "--region", "--output", "--query", "--endpoint-url", "--color"]);
			if (!service || service === "help") return undefined;
			if (service === "s3" && (op === "ls" || op === "presign")) return undefined;
			if (service === "sso" && (op === "login" || op === "logout")) return undefined;
			if (service === "configure" && (op === "list" || op === "get" || op === "list-profiles")) return undefined;
			return op && AWS_READ_OP.test(op) ? undefined : `aws ${service} ${op ?? ""} isn't a read`;
		}
		case "gh":
		case "glab": {
			if (allowRemote) return undefined;
			const [noun, verb] = afterOptions(args, ["-R", "--repo"]);
			if (noun === "api") {
				const method = flagValue(args, ["-X", "--method"]);
				const hasBody = args.some((a) => /^(-f|-F|--field|--raw-field|--input)(=|$)/.test(a));
				return hasBody || (method && !/^GET$/i.test(method)) ? `${program} api write` : undefined;
			}
			if (noun === "auth" || noun === "version" || noun === "help") return undefined;
			return verb && GH_READ.has(verb) ? undefined : `${program} ${noun ?? ""} ${verb ?? ""} isn't a read`;
		}
		case "kubectl": {
			const [sub, sub2] = afterOptions(args, ["-n", "--namespace", "--context", "-o", "--output", "--kubeconfig"]);
			if (sub === "config") return sub2 === "view" || sub2?.startsWith("get-") || sub2 === "current-context" ? undefined : "kubectl config change";
			if (sub === "auth" && sub2 === "can-i") return undefined;
			return sub && KUBECTL_READ.has(sub) ? undefined : `kubectl ${sub ?? ""} isn't a read`;
		}
		case "cargo": {
			if (args[0] === "install") return "cargo install writes outside the repo";
			const manifest = flagValue(args, ["--manifest-path"]) ?? "";
			const dash = args.indexOf("--");
			if (args[0] === "run" && manifest.includes("/skills/") && dash >= 0) {
				const sub = args[dash + 1];
				return sub && SKILL_CLI_READ.has(sub) ? undefined : `skill CLI \`${sub ?? ""}\` writes to a remote service`;
			}
			return undefined;
		}
		case "brew":
			return ["list", "info", "search", "--prefix", "leaves", "deps", "outdated", "config", "doctor"].includes(args[0] ?? "")
				? undefined
				: "brew changes the system";
		case "npm":
		case "pnpm":
		case "yarn":
		case "bun":
			if (args.includes("-g") || args.includes("--global") || args[0] === "publish") return `${program} global install/publish`;
			return undefined;
	}
	if (SKILL_CLIS.has(program)) {
		const sub = args.find((a) => !a.startsWith("-"));
		return sub && SKILL_CLI_READ.has(sub) ? undefined : `${program} ${sub ?? ""} writes to a remote service`;
	}
	return undefined;
}

/** Split on shell control operators. Quotes are ignored on purpose: over-splitting only over-blocks. */
function splitSegments(command: string): string[] {
	return command
		.replace(/\\\n/g, " ")
		.split(/&&|\|\||[;&|\n`]|\$\(|[()]/)
		.map((s) => s.trim())
		.filter(Boolean);
}

function tokenize(segment: string): string[] {
	const words: string[] = [];
	const re = /"((?:[^"\\]|\\.)*)"|'([^']*)'|(\S+)/g;
	for (const m of segment.matchAll(re)) words.push(m[1] ?? m[2] ?? m[3]);
	return words;
}

/** Drop env assignments, redirections and wrapper commands (`env`, `nohup`, `timeout 10`, ...). */
function unwrap(words: string[]): string[] {
	const out = words.filter((w, i) => !/^\d*[<>]/.test(w) && !/^\d*[<>]/.test(words[i - 1] ?? "x"));
	let i = 0;
	while (i < out.length) {
		const w = out[i];
		if (/^[A-Za-z_][A-Za-z0-9_]*=/.test(w)) i++;
		else if (WRAPPERS.has(path.basename(w))) {
			i++;
			while (out[i]?.startsWith("-")) i++;
		} else if (path.basename(w) === "timeout") {
			i++;
			while (out[i]?.startsWith("-")) i++;
			i++;
		} else break;
	}
	return out.slice(i);
}

function checkRedirects(segment: string, cwd: string, roots: string[]): string | undefined {
	for (const m of segment.matchAll(/\d*>>?\s*(?!&)("[^"]*"|'[^']*'|[^\s;&|]+)/g)) {
		const target = m[1].replace(/^["']|["']$/g, "");
		if (target === "/dev/null" || target === "/dev/stdout" || target === "/dev/stderr") continue;
		if (!writable(resolvePath(target, cwd), roots)) return `redirects into ${target}, outside every jj repo`;
	}
	return undefined;
}

function subcommand(args: string[], valueFlags: string[]): string | undefined {
	return afterOptions(args, valueFlags)[0];
}

function afterOptions(args: string[], valueFlags: string[]): string[] {
	const rest: string[] = [];
	for (let i = 0; i < args.length; i++) {
		const a = args[i];
		if (a.startsWith("-")) {
			if (valueFlags.includes(a)) i++;
			continue;
		}
		rest.push(a);
	}
	return rest;
}

function flagValue(args: string[], flags: string[]): string | undefined {
	for (let i = 0; i < args.length; i++) {
		const a = args[i];
		for (const f of flags) {
			if (a === f) return args[i + 1];
			if (a.startsWith(`${f}=`)) return a.slice(f.length + 1);
			if (f.length === 2 && a.startsWith(f) && a.length > 2 && !a.startsWith("--")) return a.slice(2);
		}
	}
	return undefined;
}

export function resolvePath(p: string, cwd: string): string {
	let expanded = p.replace(/^~(?=$|\/)/, os.homedir()).replace(/^\$HOME(?=$|\/)/, os.homedir());
	if (expanded.startsWith("@")) expanded = expanded.slice(1);
	return path.resolve(cwd, expanded);
}

/** Whether a worker may write `abs`: inside `roots` or any jj working copy, where jj can undo it, but never jj's own store. */
export function writable(abs: string, roots: string[]): boolean {
	if (abs.split(path.sep).includes(".jj")) return false;
	return roots.some((r) => abs === r || abs.startsWith(r.endsWith("/") ? r : `${r}/`)) || inJjWorkingCopy(abs);
}

function inJjWorkingCopy(abs: string): boolean {
	for (let dir = abs; ; dir = path.dirname(dir)) {
		if (fs.existsSync(path.join(dir, ".jj"))) return true;
		if (dir === path.dirname(dir)) return false;
	}
}
