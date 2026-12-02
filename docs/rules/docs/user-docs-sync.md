---
id: user-docs-sync
title: README and the migration guide ship with the change that breaks them
cluster: docs
status: active
triggers:
  - removing or renaming anything public
  - changing a public field's type or a return type's shape
  - adding a builder method or feature flag a user upgrading would search for
  - about to grep for a name you just renamed
  - a multi-PR arc concludes (floor reached, major version, sweep finished)
symbols: [README.md, migration-6.0.md]
related: [changelog-entry, public-api-examples, restrict-after-callers, modernize-touched-modules]
precedents: ["#549", "#771", "#884", "#1487"]
---

Treat `README.md` and the **next major's** migration guide as public API: a breaking change
updates both in the same PR. `main` is 6.0 development, so the live guide is
`docs/migration-6.0.md`. `docs/migration-5.0.md` (5.6.0 was the last 5.x release from `main`)
is a frozen record like `docs/migration-4.0.md`, `docs/migration-3.0.md`, and `MIGRATION.md`.
Frozen guides get no new sections, but a rename can still strand their prose, so they stay in
the grep set below.

Update the migration guide when the PR:

- removes or renames a public type, struct field, enum variant, method, or re-export;
- changes a public field's type (`String` → typed enum, `bool` → mode enum);
- changes the shape of a return type (a `Subscription<T>::next()` envelope, a new `Result`
  variant);
- adds or removes a public builder method, callback hook, or feature flag an upgrading user
  would search for.

A new section also adds its row to the guide's **Contents** table, with a class and, for any
class but `compile`, an Audit note. The classes and the two serde rules are defined once, in the
[Contents legend](../../migration-6.0.md#contents); classify against what code written for the
last 5.x release sees, checked at that tag rather than at `HEAD`, and read the section you wrote,
not its title. `just rules-check` (check 7 in `tools/check-rules-graph.sh`) fails when the rows
and the `###` sections differ in number, order or title, when a row's link is not its heading's
GitHub slug, when a class is not one the legend defines, or when any `(#anchor)` link in the
guide resolves to no heading. It cannot check that a class is right: upgraders use the table to
find what needs a manual audit, so a wrong class hides a runtime break.

Update `README.md` when the PR touches code in a README example, removes a variant its `match`
blocks handle, or establishes a new happy-path idiom (`is_terminal()` over magic-string
compares). Cross-link both ways: a new migration section is reachable from README prose near
the example it explains, and the README's "📚 Migrating?" list gains the new guide.

## The grep is not enough — read the hits

Before opening the PR, grep `README.md`, every `docs/*.md`, and module-level rustdoc for every
name you changed, removed, or replaced. Stale references are blockers.

Then **read each hit**. `cargo test --doc` compiles only `# Examples` blocks in `.rs` files; a
```rust block in `README.md` or `docs/*.md` is prose with no CI gate. Mentally compile each
snippet: do the identifiers exist, do the methods chain on those receivers, are the field types
still spelled that way?

To compile rather than eyeball: copy each block containing `fn main` into `src/bin/*.rs` of a
scratch crate depending on `ibapi = { path = "<repo>", features = ["sync"] }` (default async
stays on, which catches sync-style `Client::connect(..)` written against the async prelude
`Client`), point `CARGO_TARGET_DIR` at the repo's `target/`, and `cargo check --bins`. Most
fences are import-less fragments; only full programs are worth the check.

When a *field* disappears, widen past rustdoc: a public method deriving its return value from
the field breaks its contract with no doc mentioning the field — `examples/` and `docs/` show it.
#576 dropped `connected: AtomicBool` as redundant; `is_connected()` then returned `true` during
a reconnect, inverting `examples/async/connection_monitoring.rs`, and every test passed.

## At the end of an arc

Per-PR greps catch what each PR touched, not the drift an arc of ten or twenty PRs accumulates.
When a multi-PR transition concludes (a floor reached, a major version, a typed-enum sweep
done), sweep `AGENTS.md`, `docs/rules/`, `README.md` and every `docs/*.md` together, as one
docs-only PR. #656 is the shape.

## Precedents

- #549 — found six `order_builder::market_order(...).condition(...).build()` chains in
  `docs/api-patterns.md` (`Order` has no `.condition()`) and `Order { lmt_price: ..., tif:
  "GTC".to_string() }` blocks in `docs/order-types.md` (real fields: `limit_price`,
  `tif: TimeInForce`), wrong for months because nothing compiles them.
- #576 → #579 → #580 — field removal inverted `is_connected()`; restored, then removed again
  with examples and docs updated in the same PR.
- #656 — end-of-arc sweep after the proto-only floor: `CLAUDE.md`, README, six `docs/` files.
- #771 — 4.0 prep: three unreleased sections had accumulated in the shipped 3.0 guide and three
  breaking changes had changelog entries but no guide section — per-PR sync had targeted the
  wrong file since 3.3.0.
- #884 — 5.0: the same failure again; thirteen "Unreleased" sections in the shipped 4.0 guide
  moved to `docs/migration-5.0.md` as §1–13, and the #845 changelog entry had been filed under
  4.2.0 though it merged after the tag.
- #1487 — Contents table for the 6.0 guide, 114 sections classed after the fact. Two of the
  four sections the issue called mixed had no compile break (§47 serde, §65 runtime), and §111
  had changed its JSON form without saying so: classing from the section text, row by row as
  each lands, is cheaper than an audit. The owner then split serde out of `mixed`
  (`compile + serde`, `serde`). Review found classes judged at `HEAD` instead of v5.6.0: §108's
  serde derive arrived in #1476 (only its `utoipa` schema changed), `OrderCancel` (§101) and
  `Gap` (§89) are new in 6.0, and v5.6.0 sent an unmodeled combo-leg code back as `3` (§2).
