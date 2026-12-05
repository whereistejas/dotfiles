/**
 * Kill-clipboard extension.
 *
 * Text deleted in pi's editors with ctrl+w, ctrl+k, ctrl+u or alt+d goes to the system clipboard as well as pi's kill
 * ring, so cmd+v brings back a prompt that a misfired chord cleared. Consecutive kills copy their accumulated text, as
 * ctrl+y would paste it.
 */

import { copyToClipboard } from "@earendil-works/pi-coding-agent";
import { Editor } from "@earendil-works/pi-tui";

import { copyKills } from "./kill-clipboard.ts";

export default function () {
	// A failed copy leaves the kill ring as the fallback; it must not surface as an unhandled rejection.
	copyKills(Editor, (text) => void copyToClipboard(text).catch(() => {}));
}
