import { getMarkdownTheme, type MessageRenderer, truncateToVisualLines } from "@earendil-works/pi-coding-agent";
import { Box, type Component, Markdown, Text, truncateToWidth } from "@earendil-works/pi-tui";

import { type Delivered, untagged } from "./inbox.ts";
import { textOf } from "./outcome.ts";

/** How many lines of its text a collapsed delivery shows, as they wrap. */
const PREVIEW_LINES = 5;

/**
 * Draws a delivery the way pi draws a tool call: a header with its kind, who it's from and how it ended, then the
 * first lines of its text, or all of it as Markdown once expanded.
 */
export const renderDelivered: MessageRenderer<Delivered> = (message, { expanded, outputPad, keyHint }, theme) => {
	const { details } = message;
	// Notices from before deliveries said what they are draw as pi draws any custom message.
	if (!details?.kind) return undefined;

	const text = untagged(textOf(message.content));
	const label = theme.fg("customMessageLabel", theme.bold(`[${details.kind}]`));
	const state = details.state ? theme.fg("dim", ` · ${details.state}`) : "";
	const box = new Box(outputPad, 1, (line) => theme.bg("customMessageBg", line));
	box.addChild(new Text(`${label} ${theme.bold(details.name)}${state}`, 0, 0));

	const color = (line: string) => theme.fg("customMessageText", line);
	if (expanded) box.addChild(new Markdown(text, 0, 0, getMarkdownTheme(), { color }));
	else {
		const hint = (hidden: number) => `${theme.fg("muted", `... (${hidden} more lines,`)} ${keyHint("app.tools.expand", "to expand")}${theme.fg("muted", ")")}`;
		box.addChild(preview(text.split("\n").map(color).join("\n"), hint));
	}
	return box;
};

/** The first lines of `text` as they wrap at the width it's drawn at, then `hint` with how many more there are. */
function preview(text: string, hint: (hidden: number) => string): Component {
	// Drawn on every frame, so the lines are kept for the width they were wrapped at.
	let drawn: { width: number; lines: string[] } | undefined;
	return {
		render: (width) => {
			if (drawn?.width !== width) {
				const { visualLines, skippedCount } = truncateToVisualLines(text, PREVIEW_LINES, width, 0, "start");
				drawn = { width, lines: skippedCount > 0 ? [...visualLines, truncateToWidth(hint(skippedCount), width)] : [...visualLines] };
			}
			return drawn.lines;
		},
		invalidate: () => {
			drawn = undefined;
		},
	};
}
