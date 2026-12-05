import assert from "node:assert/strict";
import test from "node:test";

import { copyKills } from "./kill-clipboard.ts";

/** Stands in for pi-tui's Editor: one line of text with a cursor and a kill ring that accumulates consecutive kills. */
function editorClass() {
	return class {
		text = "";
		cursor = 0;
		lastKill = false;
		ring: string[] = [];
		killRing = ((ring) => ({
			peek: () => ring.at(-1),
			get length() {
				return ring.length;
			},
		}))(this.ring);

		kill(text: string, prepend: boolean) {
			if (!text) return;
			if (this.lastKill && this.ring.length > 0) {
				const last = this.ring.pop();
				this.ring.push(prepend ? text + last : last + text);
			} else {
				this.ring.push(text);
			}
			this.lastKill = true;
		}

		deleteToEndOfLine() {
			this.kill(this.text.slice(this.cursor), false);
			this.text = this.text.slice(0, this.cursor);
		}

		deleteToStartOfLine() {
			this.kill(this.text.slice(0, this.cursor), true);
			this.text = this.text.slice(this.cursor);
			this.cursor = 0;
		}

		deleteWordBackwards() {
			const start = this.text.slice(0, this.cursor).trimEnd().lastIndexOf(" ") + 1;
			this.kill(this.text.slice(start, this.cursor), true);
			this.text = this.text.slice(0, start) + this.text.slice(this.cursor);
			this.cursor = start;
		}

		deleteWordForward() {
			const end = this.text.indexOf(" ", this.cursor + 1);
			const stop = end === -1 ? this.text.length : end;
			this.kill(this.text.slice(this.cursor, stop), false);
			this.text = this.text.slice(0, this.cursor) + this.text.slice(stop);
		}

		type() {
			this.lastKill = false;
		}
	};
}

function load() {
	const Editor = editorClass();
	const copied: string[] = [];
	copyKills(Editor, (text) => copied.push(text));
	return { Editor, copied };
}

test("ctrl+k after a jump to the start copies the whole cleared prompt", () => {
	const { Editor, copied } = load();
	const editor = new Editor();
	editor.text = "fix the login redirect";

	editor.deleteToEndOfLine();

	assert.equal(editor.text, "");
	assert.deepEqual(copied, ["fix the login redirect"]);
});

test("every kill copies what it deleted", () => {
	const { Editor, copied } = load();
	const editor = new Editor();

	editor.text = "one two";
	editor.cursor = 7;
	editor.deleteWordBackwards();
	editor.type();
	editor.text = "three four";
	editor.cursor = 5;
	editor.deleteToStartOfLine();
	editor.type();
	editor.text = "five six";
	editor.cursor = 0;
	editor.deleteWordForward();

	assert.deepEqual(copied, ["two", "three", "five"]);
});

test("consecutive kills copy the accumulated text, as ctrl+y would paste it", () => {
	const { Editor, copied } = load();
	const editor = new Editor();
	editor.text = "one two three";
	editor.cursor = 13;

	editor.deleteWordBackwards();
	editor.deleteWordBackwards();

	assert.deepEqual(copied, ["three", "two three"]);
});

test("a kill that deletes nothing leaves the clipboard alone", () => {
	const { Editor, copied } = load();
	const editor = new Editor();
	editor.text = "kept";
	editor.cursor = 4;

	editor.deleteToEndOfLine();

	assert.deepEqual(copied, []);
});

test("killing the same text again copies it again", () => {
	const { Editor, copied } = load();
	const editor = new Editor();

	editor.text = "same";
	editor.deleteToEndOfLine();
	editor.type();
	editor.text = "same";
	editor.deleteToEndOfLine();

	assert.deepEqual(copied, ["same", "same"]);
});

test("loading twice, as pi's /reload does, copies once per kill", () => {
	const Editor = editorClass();
	const copied: string[] = [];
	copyKills(Editor, (text) => copied.push(`stale ${text}`));
	copyKills(Editor, (text) => copied.push(text));
	const editor = new Editor();
	editor.text = "once";

	editor.deleteToEndOfLine();

	assert.deepEqual(copied, ["once"]);
});
