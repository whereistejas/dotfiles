/** pi-tui's Editor methods that delete text into its kill ring. */
const KILLS = ["deleteToStartOfLine", "deleteToEndOfLine", "deleteWordBackwards", "deleteWordForward"] as const;
const ORIGINALS = Symbol.for("pi-kill-clipboard:originals");

type Kills = Record<(typeof KILLS)[number], () => void>;

interface Killer extends Kills {
	/** Private in pi-tui's types, but the only place a kill's text, accumulated over consecutive kills, is kept. */
	killRing: { peek(): string | undefined; readonly length: number };
}

/**
 * Makes every kill on an instance of `editorClass` also hand the kill ring's newest entry to `copy`. Wraps the original
 * methods each time, so loading again (pi's /reload) replaces the wrappers instead of stacking them.
 */
export function copyKills(editorClass: { prototype: object }, copy: (text: string) => void): void {
	const proto = editorClass.prototype as Killer & { [ORIGINALS]?: Kills };
	const originals = (proto[ORIGINALS] ??= Object.fromEntries(KILLS.map((name) => [name, proto[name]])) as Kills);

	for (const name of KILLS) {
		proto[name] = function (this: Killer) {
			const { length } = this.killRing;
			const newest = this.killRing.peek();

			originals[name].call(this);

			const killed = this.killRing.peek();
			if (killed !== undefined && (this.killRing.length !== length || killed !== newest)) copy(killed);
		};
	}
}
