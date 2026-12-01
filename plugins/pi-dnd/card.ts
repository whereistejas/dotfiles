import { type EntryRenderer, getMarkdownTheme, type MessageRenderer, type MessageRenderOptions, type Theme, truncateToVisualLines } from "@earendil-works/pi-coding-agent";
import { Box, type Component, Markdown, Text, truncateToWidth } from "@earendil-works/pi-tui";

import { type Delivered, type Tick, untagged } from "./inbox.ts";
import { textOf } from "./outcome.ts";

/** How many lines of its text a collapsed delivery shows, as they wrap. */
const PREVIEW_LINES = 5;

/** What a card is headed with: a kind, who it's from and how it ended. */
interface Head {
	kind: string;
	name: string;
	state?: string;
}

type Options = Pick<MessageRenderOptions, "expanded" | "outputPad" | "keyHint">;

/** Draws a delivery the way card draws any: see there. */
export const renderDelivered: MessageRenderer<Delivered> = (message, options, theme) => {
	const { details } = message;
	// Notices from before deliveries said what they are draw as pi draws any custom message.
	if (!details?.kind) return undefined;
	return card(details, untagged(textOf(message.content)), options, theme);
};

/** Draws a golem's tick the same way, as an entry pi renders and never sends to the model. */
export const renderTick: EntryRenderer<Tick> = ({ data }, { expanded, keyHint }, theme) => {
	if (!data) return undefined;
	return card({ kind: "tick", name: data.name, state: data.state }, data.text, { expanded, keyHint, outputPad: 1 }, theme);
};

/**
 * Draws a card the way pi draws a tool call: a header with its kind, who it's from and how it ended, then the first
 * lines of its text, or all of it as Markdown once expanded.
 */
function card(head: Head, text: string, { expanded, outputPad, keyHint }: Options, theme: Theme): Component {
	const label = theme.fg("customMessageLabel", theme.bold(`[${head.kind}]`));
	const state = head.state ? theme.fg("dim", ` · ${head.state}`) : "";
	const box = new Box(outputPad, 1, (line) => theme.bg("customMessageBg", line));
	box.addChild(new Text(`${label} ${theme.bold(head.name)}${state}`, 0, 0));

	const color = (line: string) => theme.fg("customMessageText", line);
	if (expanded) box.addChild(new Markdown(text, 0, 0, getMarkdownTheme(), { color }));
	else {
		const hint = (hidden: number) => `${theme.fg("muted", `... (${hidden} more lines,`)} ${keyHint("app.tools.expand", "to expand")}${theme.fg("muted", ")")}`;
		box.addChild(preview(text.split("\n").map(color).join("\n"), hint));
	}
	return box;
}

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
