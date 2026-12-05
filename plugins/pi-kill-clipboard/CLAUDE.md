# pi-kill-clipboard

Copies text deleted in pi's editors (ctrl+w, ctrl+k, ctrl+u, alt+d) to the system
clipboard as well as pi's kill ring, so cmd+v undoes a misfired chord.

The shared rules (tests first, code hygiene, commits) are in `../CLAUDE.md`.

pi loads `index.ts` through `jiti`, so there is no build step. After an edit, run
`/reload` in a running pi, or load only this extension into a fresh one with
`pi --no-extensions --extension .`.

## Tests

Run `node --test`. The logic lives in `kill-clipboard.ts`, which loads without pi
runtime dependencies; `kill-clipboard.test.ts` drives it with a fake `Editor`.

## pi runtime

It wraps four methods on pi-tui's `Editor.prototype` and reads the editor's private
`killRing`, so every editor, custom ones included, copies its kills. A pi upgrade that
renames those methods silently stops the copying, and one that renames the field makes
the kills throw; check both in `@earendil-works/pi-tui/dist/components/editor.js` after
upgrading.
