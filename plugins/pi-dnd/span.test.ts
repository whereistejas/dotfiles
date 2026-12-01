import assert from "node:assert/strict";
import test from "node:test";

import { parseSpan } from "./span.ts";

test("a span is a positive whole number and a unit, in seconds", () => {
	const cases: [string, number | "invalid"][] = [
		["30s", 30],
		["5m", 300],
		["2h", 7200],
		["90s", 90],
		["4294967295s", 4294967295],
		["0s", "invalid"],
		["5", "invalid"],
		["m", "invalid"],
		["5d", "invalid"],
		["-5m", "invalid"],
		["1.5h", "invalid"],
		[" 5m", "invalid"],
		["5 m", "invalid"],
		["4294967296s", "invalid"],
		["", "invalid"],
	];

	for (const [text, expected] of cases) {
		const observed = (() => {
			try {
				return parseSpan(text);
			} catch (error) {
				assert.match(String(error), /isn't a duration/);
				return "invalid";
			}
		})();
		assert.deepEqual([text, observed], [text, expected]);
	}
});
