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
  - adding a migration-guide section, or citing one from the CHANGELOG, another section or a node
symbols: [README.md, migration-6.0.md, migration-7.0.md]
related: [changelog-entry, public-api-examples, restrict-after-callers, modernize-touched-modules]
precedents: ["#549", "#771", "#884", "#1487", "#1489", "#1535", "#1539", "#1529", "#1541"]
---

Treat `README.md` and the **next major's** migration guide as public API: a breaking change
updates both in the same PR. `main` is 6.x and takes no breaking changes; they park on
`release/7.x`, whose live guide is `docs/migration-7.0.md` (`main` has none).
`docs/migration-6.0.md` (shipped with 6.0.0) and `docs/migration-5.0.md` are frozen records like
`docs/migration-4.0.md`, `docs/migration-3.0.md`, and `MIGRATION.md`.
Frozen guides get no new sections, but a rename can still strand their prose, so they stay in
the grep set below.

The rules below are for the live guide, `docs/migration-7.0.md` on `release/7.x`, which copies
`docs/migration-6.0.md`'s layout. `just rules-check` checks 7 and 8 follow it. Update that
guide when the PR:

- removes or renames a public type, struct field, enum variant, method, or re-export;
- changes a public field's type (`String` → typed enum, `bool` → mode enum);
- changes the shape of a return type (a `Subscription<T>::next()` envelope, a new `Result`
  variant);
- adds or removes a public builder method, callback hook, or feature flag an upgrading user
  would search for.

The guide groups its sections under `## Area` headings (crate-wide, errors, client, contracts,
orders, market data, historical, accounts, news). A new section goes at the end of its area, as
an unnumbered `### Title`. Pick the area of the API the upgrader's code calls: Errors holds only
changes to the `Error` and `ValidationError` types themselves, and a request that now returns a
different error goes in that request's area. Cite a section anywhere — the CHANGELOG, another
section, a rule node — by its heading's anchor link, never by position.

A new section also adds its row to its area's table in the guide's **Contents**, with a class
and, for any class but `compile`, an Audit note. The classes and the two serde rules are defined
once, in the [Contents legend](../../migration-6.0.md#contents); classify against what code
written for the last 5.x release sees, checked at that tag rather than at `HEAD`, and read the
section you wrote, not its title.

`just rules-check` (checks 7 and 8 in `tools/check-rules-graph.sh`) fails when:

- the area tables and the `##` areas, or the rows and the `###` sections, differ in number,
  order, title or area; a row's link is not its heading's GitHub slug; or a class is not one the
  legend defines;
- the guide has a numbered `###` heading or a `§N`;
- an `(#anchor)` link in the guide, or an inline or reference-style `migration-7.0.md#anchor`
  link in `CHANGELOG.md`, `README.md`, `docs/` or the skills, resolves to no heading, so renaming
  a heading fails until its citations follow;
- those files cite the guide by number (`migration-7.0.md §N`, `migration guide §N`), or
  CHANGELOG's `[Unreleased]` holds any `§N`.

A bare `§N` outside `[Unreleased]` is not checked, because it also cites the frozen guides and
skill sections. The gate cannot check that a class is right either: upgraders use the table to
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
  four sections the issue called mixed had no compile break (wire enums: serde; order codes
  outside 200-399: runtime), and the `contract_month` `Option<Expiry>` section had changed its
  JSON form without saying so: classing from the section text, row by row as each lands, is
  cheaper than an audit. The owner then split serde out of `mixed` (`compile + serde`, `serde`).
  Review found classes judged at `HEAD` instead of v5.6.0: `DepthMarketDataDescription`'s serde
  derive arrived in #1476 (only its `utoipa` schema changed), `OrderCancel` and `Gap` are new in
  6.0, and v5.6.0 sent an unmodeled combo-leg code back as `3`.
- #1489 — section numbers (§1–§117, in merge order) dropped for areas and anchor links. Every
  concurrent breaking PR took "the next number", so each merge forced the others to renumber
  their heading, Contents row, CHANGELOG citation and in-guide cross-references (all of
  #1455–#1459 did). A scripted pass rewrote the 139 `[Unreleased]` citations
  (`git show 13331bd8:CHANGELOG.md | awk '/^## \[Unreleased\]/{f=1;next} /^## \[/{exit} f' | grep -o '§[0-9]*' | wc -l`)
  and every in-guide one; check 8 now resolves every `migration-6.0.md#anchor` link from outside
  the guide and rejects numbered citations. Review mutated the gate's inputs; each now fails it:
  a "migration guide" plus section-number citation and a bare section number in `[Unreleased]`,
  the extensionless `migration-6.0` form in a node, a reference-style link to a missing anchor,
  an uppercase anchor, and a `###` above the first area.
- #1535 — 6.0.0 released; `main` became 6.x with no breaking changes until a 7.0 opens, so
  `migration-6.0.md` froze and there is no live guide. Four open "6.0:" breaking PRs (#1529,
  #1530, #1532, #1533) stayed out of the release by owner decision.
- #1539 — `release/7.x` opened as a parking lot for breaking changes; CI triggers on it once
  `main` is merged in. The four "7.0:" PRs retargeted to it. 7.0 itself is not opened, so still no live guide.
- #1529 — first parked 7.0 change with a migration section: started `docs/migration-7.0.md` on
  `release/7.x` and pointed `just rules-check` checks 7 and 8 at it, since the 6.0 guide is frozen.
- #1541 — branch-policy prose follows the live guide #1529 started: AGENTS.md, `/ship`, README,
  `place-vs-submit` and the 6.0 guide's forward pointer name `docs/migration-7.0.md`. `release/7.x`
  stays a parking lot; nothing releases from it until 7.0 is opened.
