import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import test from "node:test";

registerHooks({
	resolve(specifier, context, next) {
		if (specifier === "@earendil-works/pi-tui") {
			return { url: "data:text/javascript,export const truncateToWidth=s=>s; export const visibleWidth=s=>s.length;", shortCircuit: true };
		}
		if (specifier === "node:child_process" && context.parentURL?.endsWith("/pi-minimal-footer/index.ts")) {
			return { url: "data:text/javascript,export const execFile=()=>{};", shortCircuit: true };
		}
		return next(specifier, context);
	},
});
const { default: extension } = await import("./index.ts");

test("session_start mounts the footer without waiting on jj or git", async (t) => {
	const handlers = new Map();
	const pi = { on: (name, handler) => handlers.set(name, handler), getSessionName: () => undefined };
	let footers = 0;
	extension(pi);
	t.after(() => handlers.get("session_shutdown")?.());

	const ctx = { cwd: process.cwd(), sessionManager: { getBranch: () => [] }, ui: { setFooter: () => { footers++; } } };
	const started = handlers.get("session_start")({}, ctx);
	const timeout = new Promise((resolve) => setTimeout(() => resolve("timeout"), 200));

	assert.notEqual(await Promise.race([started, timeout]), "timeout");
	assert.equal(footers, 1);
});

test("turn_end refreshes the rev without holding up the turn", async () => {
	const handlers = new Map();
	extension({ on: (name, handler) => handlers.set(name, handler) });

	const ended = handlers.get("turn_end")({}, { cwd: process.cwd() });
	const timeout = new Promise((resolve) => setTimeout(() => resolve("timeout"), 200));

	assert.notEqual(await Promise.race([ended, timeout]), "timeout");
});
