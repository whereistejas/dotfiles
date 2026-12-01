const UNITS = { s: 1, m: 60, h: 3600 } as const;
/** The daemon reads the number as a u32. */
const MAX_NUMBER = 4_294_967_295;

/** A duration as a golem's maker writes it and the daemon reads it: a positive whole number and a unit, `s`, `m` or `h`, as in `30s`. Its length in seconds. */
export function parseSpan(text: string): number {
	const match = /^(\d+)([smh])$/.exec(text);
	const count = match ? Number(match[1]) : 0;
	if (!match || count === 0 || count > MAX_NUMBER) throw new Error(`"${text}" isn't a duration: a positive number and s, m or h, as in 30s`);
	return count * UNITS[match[2] as keyof typeof UNITS];
}
