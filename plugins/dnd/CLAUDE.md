# dnd

The orchestrator for pi actors: each actor is a pi session, the nvim server its terminal runs in,
and optionally a jj workspace it owns. A daemon owns the registry of actors and routes the messages
between them; pi, servery.nvim and the `dnd` CLI are its clients. Today the crate holds only the
types.

The shared rules (tests first, code hygiene, commits) are in `../CLAUDE.md`.

## Tests

`cargo test` from this folder.

## Rust style

Borrowed from another project's `CLAUDE.md`.

- Separate logically distinct function blocks with blank lines.
- Split inherent impl blocks by concern (construction, parsing, querying, mutation); keep trait
  impls separate and avoid gratuitous one-method blocks.
- Imports go at module scope, including tests. Group `std`, external crates, workspace crates,
  `crate`, `super`, then `self`, with blank lines between groups. No glob imports.
- Import a module's own submodules through `self::`, never through `crate::` and the module's own
  path.
- Re-export only at a crate boundary; otherwise import items from their defining module.
- Keep visibility as narrow as callers need. Do not widen it for tests.
- Match enums exhaustively. On non-enum inputs, an unknown value must not silently map to a real
  variant.
- A struct whose fields constrain each other is an enum. When one field decides which others mean
  anything, or can be computed from them, give each variant only its own fields and derive the rest
  with a method. Signs: an `unreachable!` on a combination of fields, a `bool` or `Option` that
  switches other fields on, parallel maps keyed by one id.
- Use `#[expect(lint, reason = "...")]`, not `#[allow]`.
- Use `From`/`TryFrom` instead of narrowing `as` casts.
- Outside tests, use `expect("<invariant>")`, not bare `unwrap()`.
- Every `unsafe` block needs a `// SAFETY:` comment. Do not clone merely to appease the borrow
  checker.
- Derive variant iteration/count with strum rather than hand-maintained lists. Derive `Default` for
  natural empty values rather than defining `NONE` constants.
- A module's `//!` doc maps its collaborating types and changes with them, using intra-doc links and
  a diagram where useful.
- A module with a folder lives in `<name>/mod.rs`; leaf modules use `<name>.rs`.
- Order module declarations, the test module, then crate-boundary re-exports, separated by blank
  lines.

## Dependencies and tests

Explain non-obvious dependencies and features. Test-only dependencies go in `[dev-dependencies]`,
and feature-only ones are optional. Commit `Cargo.lock`.

Tests set only what they exercise, reuse shared builders, table-drive related cases and compare
coherent observed tuples or structs. Comments explain the rule, not ticket history.
