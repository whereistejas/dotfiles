import assert from "node:assert/strict";
import test from "node:test";

import { Inbox, type InboxPi } from "./inbox.ts";
import type { Body, Envelope, PiLine, Sender } from "./wire.ts";

const ORC = "01a20d51-6ee6-715e-835b-c0883aedcaee";
const GOBLIN = "01a20d51-6ee6-715e-835b-c0883aedcaef";

type Call = { user: string; deliverAs: string } | { notice: string };

function fake() {
	const calls: Call[] = [];
	const sent: PiLine[] = [];
	const pi: InboxPi = {
		sendUserMessage: (text, { deliverAs }) => calls.push({ user: text, deliverAs }),
		sendMessage: ({ content }) => calls.push({ notice: content }),
	};
	return { calls, sent, inbox: new Inbox(pi, (line) => sent.push(line)) };
}

const envelope = (id: string, body: Body, from: Sender = { actor: ORC }): Envelope => ({ id, from, to: GOBLIN, body, at: { secs_since_epoch: 0, nanos_since_epoch: 0 } });

const answered = { answered: { text: "All green", transcript: "/s/goblin.jsonl" } };

test("the body and its when_busy pick how pi takes a message", () => {
	const cases: [string, Body, string][] = [
		["input to steer", { input: { text: "skip the tests", when_busy: "steer" } }, "steer"],
		["input to queue", { input: { text: "then the docs", when_busy: "queue" } }, "followUp"],
		["request to queue", { request: { text: "what's left?", when_busy: "queue" } }, "followUp"],
		["reply", { reply: { re: "m0", outcome: answered } }, "steer"],
		["report", { report: answered }, "steer"],
		["down", { down: { actor: GOBLIN, exit: { code: 1, tail: ["panic"] } } }, "steer"],
		["notice", { notice: "freed" }, "no turn"],
	];

	for (const [name, body, expected] of cases) {
		const { calls, inbox } = fake();
		inbox.deliver(envelope("m1", body));
		const observed = calls.map((call) => ("user" in call ? call.deliverAs : "no turn"));
		assert.deepEqual([name, observed], [name, [expected]]);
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
		const text = calls.map((call) => ("user" in call ? call.user : call.notice))[0];
		assert.match(text, expected, name);
	}
});

test("a queued message is accepted once pi queues it and consumed once it reaches the conversation", () => {
	const { calls, sent, inbox } = fake();
	inbox.deliver(envelope("m1", { request: { text: "what's left?", when_busy: "steer" } }));
	assert.deepEqual(sent, []);

	const text = (calls[0] as { user: string }).user;
	inbox.input(text, true);
	assert.deepEqual(sent, [{ accepted: "m1" }]);

	inbox.seen("something the user typed");
	inbox.seen(text);
	assert.deepEqual(sent, [{ accepted: "m1" }, { consumed: "m1" }]);
});

test("a message that starts a run is accepted only once it reaches the conversation, since starting can fail", () => {
	const { calls, sent, inbox } = fake();
	inbox.deliver(envelope("m1", { input: { text: "skip the tests", when_busy: "steer" } }, "user"));
	inbox.input((calls[0] as { user: string }).user, false);
	assert.deepEqual(sent, []);

	inbox.seen((calls[0] as { user: string }).user);
	assert.deepEqual(sent, [{ accepted: "m1" }, { consumed: "m1" }]);
});

test("a message pi never took stays unacked, and goes to pi again when the daemon delivers it again", () => {
	const { calls, sent, inbox } = fake();
	const lost = envelope("m1", { input: { text: "skip the tests", when_busy: "steer" } }, "user");
	inbox.deliver(lost);
	inbox.deliver(lost);
	assert.equal(calls.length, 2);
	assert.deepEqual(sent, []);
});

test("a message pi took is accepted again when delivered again, not shown twice", () => {
	const { calls, sent, inbox } = fake();
	const twice = envelope("m1", { input: { text: "skip the tests", when_busy: "steer" } }, "user");
	inbox.deliver(twice);
	inbox.input((calls[0] as { user: string }).user, true);
	inbox.deliver(twice);
	assert.equal(calls.length, 1);
	assert.deepEqual(sent, [{ accepted: "m1" }, { accepted: "m1" }]);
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
	assert.deepEqual(calls.map((call) => ("user" in call ? "user" : "notice")), ["user", "notice"]);
	assert.deepEqual(sent, [{ accepted: "m2" }]);

	inbox.release();
	assert.equal(calls.length, 2);
});

test("a notice is accepted at once and never consumed, since it starts no turn", () => {
	const { calls, sent, inbox } = fake();
	inbox.deliver(envelope("m1", { notice: "freed" }, "daemon"));
	inbox.seen((calls[0] as { notice: string }).notice);
	assert.deepEqual(sent, [{ accepted: "m1" }]);
});
