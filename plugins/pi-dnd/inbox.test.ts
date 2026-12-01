import assert from "node:assert/strict";
import test from "node:test";

import { type Delivered, Inbox, type InboxPi, MESSAGE_TYPE, NOTICE_TYPE, TICK_TYPE, type Tick, untagged } from "./inbox.ts";
import type { Body, Envelope, PiLine, Sender } from "./wire.ts";

const ORC = "01a20d51-6ee6-715e-835b-c0883aedcaee";
const GOBLIN = "01a20d51-6ee6-715e-835b-c0883aedcaef";
const STRANGER = "01a20d51-6ee6-715e-835b-c0883aedcaf0";
const NAMES = { [ORC]: "orc", [GOBLIN]: "scout" };

type Call = { customType: string; content: string; details: Delivered; turn: string };

/** A pi that takes what it's handed, but shows nothing in the conversation until told. */
function fake() {
	const calls: Call[] = [];
	const sent: PiLine[] = [];
	const entries: { customType: string; data: Tick }[] = [];
	const pi: InboxPi = {
		appendEntry: (customType, data) => entries.push({ customType, data }),
		sendMessage: ({ customType, content, display, details }, { triggerTurn, deliverAs }) => {
			assert.equal(display, true);
			calls.push({ customType, content, details, turn: triggerTurn ? (deliverAs ?? "no mode") : "no turn" });
		},
	};
	return { calls, sent, entries, inbox: new Inbox(pi, (line) => sent.push(line)) };
}

const envelope = (id: string, body: Body, from: Sender = { actor: ORC }): Envelope => ({
	id,
	from,
	to: GOBLIN,
	body,
	at: { secs_since_epoch: 0, nanos_since_epoch: 0 },
	names: NAMES,
});

const answered = { answered: { text: "All green", transcript: "/s/goblin.jsonl" } };

test("the body and its when_busy pick how pi takes a message, and a notice goes in as its own type", () => {
	const cases: [string, Body, string, string][] = [
		["input to steer", { input: { text: "skip the tests", when_busy: "steer" } }, MESSAGE_TYPE, "steer"],
		["input to queue", { input: { text: "then the docs", when_busy: "queue" } }, MESSAGE_TYPE, "followUp"],
		["request to queue", { request: { text: "what's left?", when_busy: "queue" } }, MESSAGE_TYPE, "followUp"],
		["reply", { reply: { re: "m0", outcome: answered } }, MESSAGE_TYPE, "steer"],
		["report", { report: answered }, MESSAGE_TYPE, "steer"],
		["down", { down: { actor: GOBLIN, exit: { code: 1, tail: ["panic"] } } }, MESSAGE_TYPE, "steer"],
		["notice", { notice: "freed" }, NOTICE_TYPE, "no turn"],
	];

	for (const [name, body, customType, turn] of cases) {
		const { calls, inbox } = fake();
		inbox.deliver(envelope("m1", body));
		assert.deepEqual([name, calls.map((call) => [call.customType, call.turn])], [name, [[customType, turn]]]);
	}
});

test("input reads as the sender wrote it, and what other actors send is tagged as theirs", () => {
	const cases: [string, Body, RegExp][] = [
		["input", { input: { text: "skip the tests", when_busy: "steer" } }, /^skip the tests$/],
		["request", { request: { text: "what's left?", when_busy: "steer" } }, /^<session-message from="[^"]+" kind="request">\n[\s\S]*what's left\?[\s\S]*<\/session-message>$/],
		["reply", { reply: { re: "m0", outcome: answered } }, /^<session-message from="[^"]+" kind="reply">\n[\s\S]*All green[\s\S]*\/s\/goblin\.jsonl[\s\S]*<\/session-message>$/],
		["report", { report: answered }, /^<goblin-report from="[^"]+" state="answered">\n[\s\S]*All green[\s\S]*\/s\/goblin\.jsonl[\s\S]*<\/goblin-report>$/],
		["cancelled report", { report: { cancelled: { partial: "Half done" } } }, /^<goblin-report from="[^"]+" state="cancelled">\n[\s\S]*Half done[\s\S]*<\/goblin-report>$/],
		["down", { down: { actor: GOBLIN, exit: { code: 1, tail: ["panic"] } } }, /^<goblin-notice actor="[^"]+">\n[\s\S]*code 1[\s\S]*panic[\s\S]*<\/goblin-notice>$/],
		["notice", { notice: { adopted: { by: ORC } } }, /^<goblin-notice>\n[\s\S]*adopted[\s\S]*<\/goblin-notice>$/],
	];

	for (const [name, body, expected] of cases) {
		const { calls, inbox } = fake();
		inbox.deliver(envelope("m1", body));
		assert.match(calls[0].content, expected, name);
	}
});

test("the transcript shows a message by its kind, who it's from by the name its envelope gives, and how it ended", () => {
	const cases: [string, Body, Sender, Omit<Delivered, "id">, Record<string, string>?][] = [
		["input from the user", { input: { text: "skip the tests", when_busy: "steer" } }, "user", { kind: "input", name: "user" }],
		["input from the Orc", { input: { text: "skip the tests", when_busy: "steer" } }, { actor: ORC }, { kind: "input", name: "orc" }],
		["request", { request: { text: "what's left?", when_busy: "steer" } }, { actor: GOBLIN }, { kind: "request", name: "scout" }],
		["reply", { reply: { re: "m0", outcome: answered } }, { actor: GOBLIN }, { kind: "reply", name: "scout", state: "answered" }],
		["report", { report: answered }, { actor: GOBLIN }, { kind: "report", name: "scout", state: "answered" }],
		["cancelled report", { report: { cancelled: { partial: null } } }, { actor: GOBLIN }, { kind: "report", name: "scout", state: "cancelled" }],
		["report from an actor its envelope doesn't name", { report: answered }, { actor: STRANGER }, { kind: "report", name: STRANGER, state: "answered" }],
		["report from an older daemon, which names nobody", { report: answered }, { actor: GOBLIN }, { kind: "report", name: GOBLIN, state: "answered" }, undefined],
		["down", { down: { actor: GOBLIN, exit: { code: 1, tail: [] } } }, "daemon", { kind: "down", name: "scout", state: "exit 1" }],
		["killed", { down: { actor: GOBLIN, exit: { code: null, tail: [] } } }, "daemon", { kind: "down", name: "scout", state: "killed" }],
		["notice", { notice: "freed" }, "daemon", { kind: "notice", name: "daemon" }],
	];

	for (const [name, body, from, expected, ...names] of cases) {
		const { calls, inbox } = fake();
		inbox.deliver({ ...envelope("m1", body, from), names: names.length > 0 ? names[0] : NAMES });
		assert.deepEqual([name, calls[0].details], [name, { id: "m1", ...expected }]);
	}
});

test("the transcript shows a message's text without the tag around it", () => {
	const cases: [string, Body, string][] = [
		["input", { input: { text: "skip the tests", when_busy: "steer" } }, "skip the tests"],
		["report", { report: answered }, "All green\n\nFull transcript: /s/goblin.jsonl"],
		["notice", { notice: "freed" }, "You were freed: you answer to nobody now and run under no policy."],
	];

	for (const [name, body, expected] of cases) {
		const { calls, inbox } = fake();
		inbox.deliver(envelope("m1", body));
		assert.equal(untagged(calls[0].content), expected, name);
	}
});

test("a message is accepted only once it reaches the conversation, since starting a run can fail and pi may drop its queue", () => {
	const { sent, inbox } = fake();
	inbox.deliver(envelope("m1", { request: { text: "what's left?", when_busy: "steer" } }));
	assert.deepEqual(sent, []);

	inbox.seen("m0");
	inbox.seen("m1");
	assert.deepEqual(sent, [{ accepted: "m1" }, { consumed: "m1" }]);
});

test("a message pi never took stays unacked, and goes to pi again when the daemon delivers it again", () => {
	const { calls, sent, inbox } = fake();
	const lost = envelope("m1", { input: { text: "skip the tests", when_busy: "steer" } }, "user");
	inbox.deliver(lost);
	inbox.deliver(lost);
	assert.equal(calls.length, 2);
	assert.deepEqual(sent, []);

	inbox.seen("m1");
	inbox.seen("m1");
	assert.deepEqual(sent, [{ accepted: "m1" }, { consumed: "m1" }]);
});

test("a message that reached the conversation is accepted again when delivered again, not shown twice", () => {
	const { calls, sent, inbox } = fake();
	const twice = envelope("m1", { input: { text: "skip the tests", when_busy: "steer" } }, "user");
	inbox.deliver(twice);
	inbox.seen("m1");
	inbox.deliver(twice);
	assert.equal(calls.length, 1);
	assert.deepEqual(sent, [{ accepted: "m1" }, { consumed: "m1" }, { accepted: "m1" }]);
});

test("while pi compacts, deliveries wait unacked and go to pi once it's done", () => {
	const { calls, sent, inbox } = fake();
	inbox.hold();
	const waiting = envelope("m1", { input: { text: "skip the tests", when_busy: "steer" } }, "user");
	inbox.deliver(waiting);
	inbox.deliver(waiting);
	inbox.deliver(envelope("m2", { notice: "freed" }, "daemon"));
	assert.deepEqual([calls, sent], [[], []]);

	inbox.release();
	assert.deepEqual(calls.map((call) => call.customType), [MESSAGE_TYPE, NOTICE_TYPE]);
	assert.deepEqual(sent, [{ accepted: "m2" }]);

	inbox.release();
	assert.equal(calls.length, 2);
});

test("a notice is accepted at once and never consumed, since it starts no turn", () => {
	const { sent, inbox } = fake();
	inbox.deliver(envelope("m1", { notice: "freed" }, "daemon"));
	inbox.seen("m1");
	assert.deepEqual(sent, [{ accepted: "m1" }]);
});

test("a tick is appended as an entry, never sent to the model: no turn, accepted at once and never consumed", () => {
	const cases: [string, Body, Tick["state"], string][] = [
		["answered", { tick: answered }, "answered", "All green"],
		["cancelled with a partial answer", { tick: { cancelled: { partial: "Half done" } } }, "cancelled", "Cancelled; work may be incomplete. Partial output:\nHalf done"],
		["cancelled before answering", { tick: { cancelled: { partial: null } } }, "cancelled", "Cancelled before answering."],
	];

	for (const [name, body, state, text] of cases) {
		const { calls, sent, entries, inbox } = fake();
		inbox.deliver(envelope("t1", body, { actor: GOBLIN }));
		inbox.seen("t1");
		assert.deepEqual([name, calls, entries, sent], [name, [], [{ customType: TICK_TYPE, data: { id: "t1", name: "scout", state, text } }], [{ accepted: "t1" }]]);
	}
});

test("a tick delivered again is accepted again, not shown twice", () => {
	const { entries, sent, inbox } = fake();
	const tick = envelope("t1", { tick: answered }, { actor: GOBLIN });

	inbox.deliver(tick);
	inbox.deliver(tick);

	assert.equal(entries.length, 1);
	assert.deepEqual(sent, [{ accepted: "t1" }, { accepted: "t1" }]);
});
