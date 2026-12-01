import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import path from "node:path";
import test, { type TestContext } from "node:test";

registerHooks({
	resolve(specifier, context, next) {
		if (specifier === "@earendil-works/pi-ai") {
			return { url: "data:text/javascript,export const getModel = () => undefined; export const complete = () => {};", shortCircuit: true };
		}
		return next(specifier, context);
	},
});
const { default: extension } = await import("./index.ts");

const cwd = path.basename(process.cwd());
const supervised = { supervised: { parent: "orc", caps: { force_push: false, subagents: false, tools: "all" } } };

/** Loads the extension into a fake pi with mocked timers: `fire` runs a pi event, `tell` says a dnd supervision on the
 * event bus, and `titles` collects every title set. */
function load(t: TestContext) {
	t.mock.timers.enable({ apis: ["setInterval", "setTimeout"] });
	const handlers = new Map();
	const listeners = new Map();
	const titles: string[] = [];
	const pi = {
		on: (name, handler) => handlers.set(name, handler),
		getSessionName: () => "task",
		events: { on: (channel, handler) => listeners.set(channel, handler) },
	};
	const ctx = { ui: { setTitle: (title) => titles.push(title) }, sessionManager: { getBranch: () => [] } };
	extension(pi);
	t.after(() => handlers.get("session_shutdown")({}, ctx));
	return {
		titles,
		fire: (name: string) => handlers.get(name)?.({}, ctx),
		tell: (supervision: unknown) => listeners.get("dnd:supervision")(supervision),
	};
}

test("the title spinner survives low-level agent_end and stops when settled", async (t) => {
	const { titles, fire } = load(t);

	await fire("agent_start");
	t.mock.timers.tick(80);
	assert.match(titles.at(-1)!, /^⠋ /);
	await fire("agent_end");
	t.mock.timers.tick(80);
	assert.match(titles.at(-1)!, /^⠙ /);
	await fire("agent_settled");
	assert.doesNotMatch(titles.at(-1)!, /^[⠋⠙] /);
	const count = titles.length;
	t.mock.timers.tick(160);
	assert.equal(titles.length, count);
});

test("the title is marked ⚫ for a free dnd actor, 🔴 for a supervised one, 🟡 for a golem, and not at all outside dnd", async (t) => {
	const cases = [
		["outside dnd", [], `task — ${cwd}`],
		["free", ["free"], `⚫ task — ${cwd}`],
		["supervised", [supervised], `🔴 task — ${cwd}`],
		["adopted", ["free", supervised], `🔴 task — ${cwd}`],
		["freed", [supervised, "free"], `⚫ task — ${cwd}`],
		["golem", [{ golem: { maker: "orc", model: "anthropic/claude-haiku-5-5", timeout: "30s" } }], `🟡 task — ${cwd}`],
	] as const;

	for (const [name, told, expected] of cases) {
		await t.test(name, async (t) => {
			const { titles, fire, tell } = load(t);

			await fire("session_start");
			for (const supervision of told) await tell(supervision);

			assert.equal(titles.at(-1), expected);
		});
	}
});

test("a supervision told before the session starts still marks the title", async (t) => {
	const { titles, fire, tell } = load(t);

	await tell("free");
	await fire("session_start");

	assert.equal(titles.at(-1), `⚫ task — ${cwd}`);
});

test("the marker leads and the spinner follows it", async (t) => {
	const { titles, fire, tell } = load(t);

	await fire("session_start");
	await tell(supervised);
	await fire("agent_start");
	t.mock.timers.tick(80);

	assert.equal(titles.at(-1), `🔴 ⠋ task — ${cwd}`);
});

test("a marked title is painted again once pi has painted its default one", async (t) => {
	const { titles, fire, tell } = load(t);

	await fire("session_start");
	await tell("free");
	const count = titles.length;
	t.mock.timers.tick(1000);

	assert.deepEqual(titles.slice(count), [`⚫ task — ${cwd}`]);
});
