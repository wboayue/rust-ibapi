# AGENTS.md

This file provides guidance to coding agents when working with code in this repository.

## Quick Start

rust-ibapi is an unofficial Rust client for the IBKR TWS API, with async and blocking clients.

The async client is on by default; features are additive:
- `cargo build` (default features) exposes the async client as `client::Client`
- `cargo build --no-default-features --features sync` enables only the blocking client
- `cargo build --no-default-features --features "sync async"` enables both; the blocking API lives under `client::blocking::Client`

## Documentation Index

### Getting Started
- [**Quick Start Guide**](docs/quick-start.md) - Get up and running in minutes
- [**Examples Guide**](docs/examples.md) - Running and writing examples
- [**Troubleshooting**](docs/troubleshooting.md) - Common issues and solutions

### Core Concepts
- [**Architecture Overview**](docs/architecture.md) - System design, components, and module organization
- [**Feature Flags**](docs/feature-flags.md) - Sync vs async modes and feature guards
- [**API Patterns**](docs/api-patterns.md) - Builder patterns, protocol versions, and common patterns

### Development
- [**Rule Nodes**](docs/rules/README.md) - Project conventions as linked nodes; indexed below under [Rule index](#rule-index)
- [**Code Style Guidelines**](docs/code-style.md) - Coding standards and conventions
- [**Build and Test**](docs/build-and-test.md) - Build commands, testing patterns, and CI
- [**Testing Patterns**](docs/testing-patterns.md) - Test fixture stratification: `MessageBusStub` / `MemoryStream` / handshake-replay listener
- [**Integration Tests**](docs/integration-tests.md) - Writing tests against a live gateway
- [**Extending the API**](docs/extending-api.md) - Adding new TWS API functionality
- [**Wire Facts**](docs/wire-facts/README.md) - Live-verified TWS behavior: what the gateway sends, accepts and rejects
- [**Blocked Issues**](docs/block-issues.md) - Work waiting on a gateway capture or paper-account setup
- [**State Machines**](docs/state-machines.md) - Explicit machines for TWS behavior: states, events, transition tables with evidence

## Versioning and branches

- **`main`** — 6.x, the maintained release line. 6.0.0 shipped the breaking changes in
  `docs/migration-6.0.md`; minors and patches follow from here, with no breaking changes
  ([user docs sync](docs/rules/docs/user-docs-sync.md)). `docs/migration-6.0.md` and
  `docs/migration-5.0.md` are frozen.
- **`release/7.x`** — parking lot for breaking changes. A breaking PR targets it, never `main`.
  Merge `main` into it to keep it current; nothing releases from it until 7.0 is opened.
- **`release/5.x`** — the previous major: critical fixes only. Support covers the current and
  previous major ([README](README.md#supported-versions)).
- **`v2-stable`**, **`v1-stable`** — not maintained.

All changes go through pull requests.

## Rule index

Detail lives in [`docs/rules/`](docs/rules/README.md), one directive per file. Follow the
link when the situation matches — the node carries the mechanics, the bug class, and the
precedents.

### Wire protocol — protobuf-only at `server_versions::PROTOBUF_REST_MESSAGES_3` (213)

- **Writing or modifying a domain decoder** → [proto-only decoding](docs/rules/wire/proto-only-decoding.md)
- **Adding a `ResponseMessage` accessor, or a public API on a proto inbound message type** →
  [proto-aware accessors](docs/rules/wire/proto-aware-accessors.md)
- **Typing a `String` field as an enum** → [wire enum typing](docs/rules/wire/enum-typing.md)
- **Parsing or formatting a date/time, or adding a request option that changes TWS's date
  rendering** → [timezone-free timestamps](docs/rules/wire/timezone-free-timestamps.md): send
  UTC in a fixed format and parse zone-free forms (epoch, `YYYYMMDD`, explicit UTC). Pass
  zoned text through as a `String`, and never resolve a zone or assume one
- **Fixtures and C# don't settle what TWS sends or accepts** (a rejection code, an absent-field
  default, units) → the `/live-probe` skill ([`.claude/skills/live-probe`](.claude/skills/live-probe/SKILL.md))
- **Accepting an order id, minting a request id, or routing by an inbound id** →
  [id partition](docs/rules/wire/id-partition.md)
- **Adding a one-shot client method, or passing a processor to a `one_shot_*` helper** →
  [one-shot narrowing](docs/rules/wire/one-shot-narrowing.md) — the `(message type, decoder)`
  pair lives on the payload's `ProtoPayload` impl, so the call site names neither

### Code structure and style

- **Adding a client method, or creating a domain module** →
  [domain module layout](docs/rules/style/domain-module-layout.md); porting a request or field
  from the C# client end to end is the `/add-tws-feature` skill
  ([`.claude/skills/add-tws-feature`](.claude/skills/add-tws-feature/SKILL.md))
- **Adding a public parameter, return value or field that is an id** →
  [id parameters](docs/rules/style/id-parameters.md): `impl Into<XId>` in, raw `i32` / `String` out
- **Writing a public function that takes four or more parameters** →
  [param budget](docs/rules/style/param-budget.md) — clippy's `too_many_arguments` only fires
  at eight, so nothing gates this
- **Naming a method or builder terminal that places an order** →
  [place vs submit](docs/rules/style/place-vs-submit.md): `place*` returns the order's
  `Subscription<PlaceOrder>`; `submit*` returns `()` or ids and leaves events to
  `order_update_stream()`
- **Exposing one or two items from an otherwise-private module** →
  [narrow re-exports](docs/rules/style/narrow-reexports.md)
- **About to write a `macro_rules!`, or reviewing one** →
  [macros last resort](docs/rules/style/macros-last-resort.md)
- **Returning an error for a bad input from a builder, constructor, `FromStr` or client method** →
  [validation vs invalid argument](docs/rules/style/validation-vs-invalid-argument.md): a data
  value that fails a check (a price, a date range) is a typed `ValidationError`; a wrong request
  shape or setting is `InvalidArgument`
- **Adding a named builder method that sets an enum, or adding a variant to such an enum** →
  [builder enum coverage](docs/rules/style/builder-enum-coverage.md) — exhaustiveness checking
  does not reach "one setter per variant"
- **Adding a tracker, matcher or state machine a caller feeds, or a timer/retry policy, a PR
  motivated by "every consumer writes this", or adding (or reviewing a PR that adds) a public
  item** → [library scope](docs/rules/style/library-scope.md):
  in only if it needs crate-private access, the crate uses it, or it states a wire fact with no
  policy; otherwise a companion crate or the consumer. Triaging PRs against it: label
  `scope:library` / `scope:borderline` / `scope:application`

### Testing

- **Adding a `pub` / `pub(crate)` fn, or checking coverage before opening a PR** →
  [coverage floor](docs/rules/testing/coverage-floor.md); measuring or raising it is the `/coverage`
  skill ([`.claude/skills/coverage`](.claude/skills/coverage/SKILL.md))
- **Reviewing a new test, asserting on captured request bytes, or testing what the dispatcher
  decides** (`order_status_stream`, `wait_for_fill`, anything in `OrderTaps`) →
  [exercise production code](docs/rules/testing/exercise-production-code.md): `MessageBusStub`
  skips the dispatcher, so a stub test there passes whatever the rule says
- **Building a response test fixture** → [fixture builders](docs/rules/testing/fixture-builders.md)
- **Writing a `#[cfg(test)] mod tests` block** → [sibling test files](docs/rules/testing/sibling-test-files.md)
- **Asserting against a version-gated API** → [derive from constants](docs/rules/testing/derive-from-constants.md)
- **Writing a doc-test that must *not* compile** → [pin compile_fail codes](docs/rules/testing/pin-compile-fail-codes.md)
- **A function that reads the clock and then branches** → [clock seams](docs/rules/testing/clock-seams.md)

### Sync / async parity

- **Touching feature-gated code, or adding a `lib.rs` doctest** →
  [feature matrix](docs/rules/parity/feature-matrix.md) — note `--features sync` is *not* the
  sync-only build; CI's `sync` leg passes `--no-default-features`
- **Reaching for `block_on`, or needing a lock inside an `async fn`** →
  [no block_on](docs/rules/parity/no-block-on.md)
- **Adding a public type with distinct sync/async impls** →
  [dual-feature types](docs/rules/parity/dual-feature-types.md)
- **Wrapping a tokio channel so both sides look alike** →
  [no parity wrappers](docs/rules/parity/no-parity-wrappers.md)
- **Consuming an async `Subscription<T>`** →
  [subscription consumer idiom](docs/rules/parity/subscription-consumer-idiom.md)

### Workflow

- **About to commit, open, or merge a PR** → [pre-PR checks](docs/rules/workflow/pre-pr-checks.md) —
  the integration crate builds are the one local-only gate; CI covers the rest. The full flow
  through merge (stacked and fork PRs, CI quirks, merge strategy) is the `/land` skill
  ([`.claude/skills/land`](.claude/skills/land/SKILL.md))
- **Triaging an issue: is it real, does it belong in the library, what fix** → the
  `/review-issue` skill ([`.claude/skills/review-issue`](.claude/skills/review-issue/SKILL.md)):
  evidence, alternatives, labels reviewed and applied; drafts the issue comment, posts it on the owner's go-ahead
- **Taking a reviewed issue to open PR** → the `/implement-issue` skill
  ([`.claude/skills/implement-issue`](.claude/skills/implement-issue/SKILL.md)): from
  `/review-issue`'s plan and the owner's chosen alternative, implement, gates, smoke test,
  independent review, PR
- **Reviewing a PR, or about to report a bug, motivation or precedent from reading code** →
  [review claims](docs/rules/workflow/review-claims.md): trace it to a production constructor
  or check it live first. Fixtures reach states production can't
- **Touching `Subscription`, a proto encoder/decoder, or any public API shape** →
  [integration crate builds](docs/rules/workflow/integration-crate-builds.md) — those crates are
  outside `default-members`, so every automated gate skips them
- **Editing a module that still carries old idioms, or a feature needs a shared helper's
  signature changed** → [modernize touched modules](docs/rules/workflow/modernize-touched-modules.md)
- **Adding `#[non_exhaustive]` / `#[must_use]`, removing a `pub` field, or narrowing to
  `pub(crate)`** → [restrict after callers](docs/rules/workflow/restrict-after-callers.md)
- **A clippy lint fires locally but not in CI, or you are upgrading Rust** →
  [pinned toolchain](docs/rules/workflow/pinned-toolchain.md)
- **Planning a change, or deferring a follow-up past the PR** →
  [plans and issues](docs/rules/workflow/plans-and-issues.md) — `plans/` is untracked
  scratch for the change at hand; open work goes in GitHub issues, cited as `#N`

### Documentation

- **Adding a `pub fn`, constructor, or builder entry point** →
  [public API examples](docs/rules/docs/public-api-examples.md)
- **Asked to make async docs match sync, or removing an `Option<T>` argument** →
  [doc parity audit](docs/rules/docs/doc-parity-audit.md) — the doc gap is the trigger, the
  signature drift underneath is the job
- **Opening a PR that changes public behavior** →
  [changelog entry](docs/rules/docs/changelog-entry.md) — same PR, under `## [Unreleased]`
- **Removing or renaming anything public** →
  [user docs sync](docs/rules/docs/user-docs-sync.md) — `README.md` and the next major's
  migration guide ship with the change; their fenced Rust snippets are compiled by nothing
- **Adding a migration-guide section, or citing one from the CHANGELOG, another section or a
  node** → [user docs sync](docs/rules/docs/user-docs-sync.md) — unnumbered, at the end of its
  area, with a classed Contents row, cited by anchor link
- **A multi-PR arc concludes** (floor reached, major version, sweep finished) →
  [end-of-arc sweep](docs/rules/docs/user-docs-sync.md#at-the-end-of-an-arc) — one docs-only PR
  over `AGENTS.md`, `docs/rules/`, `README.md` and `docs/`
- **Cutting a release or drafting release notes** → the `/release` skill
  ([`.claude/skills/release`](.claude/skills/release/SKILL.md))
- **Establishing, changing, or retiring a project convention** →
  [maintaining the rule graph](#maintaining-the-rule-graph), below

Rule numbers are retired; resolve an old "rule N" citation via
[retired rule numbers](docs/rules/README.md#retired-rule-numbers).

## Maintaining the rule graph

Nodes ship in the PR that makes their claim true, not afterwards. Mechanics — frontmatter,
trigger phrasing, clusters, `status` — are in the [rules README](docs/rules/README.md). These
have to fire without opening it, because **`just rules-check` validates structure only** (the
checks are listed in the header of `tools/check-rules-graph.sh`) and cannot tell whether a node
is still true.

- **Establishing, changing, or retiring a convention** → it gets a node and one index line
  above, or it is not a convention. Changed: rewrite the directive, extend `precedents`.
  Retired: `status: historical`, drop the index line, never delete the node — a concluded arc
  has no trigger, but its reasoning is the expensive part.
- **Deleting or renaming anything a node might cite** → `grep -rn <symbol> docs/rules/`
  in the same PR. A node describing a function that no longer exists reads exactly like one
  that is correct.
- **Writing a count or completeness claim** — "all N sites", "fully applied", "zero remaining",
  "every `pub fn`" → run the command that produces it as you write it, and leave the command in
  the node. Checking that a cited symbol exists does not check a count, and this is the claim
  class that has been wrong most often — twice in prose warning about invented counts.
- **Landing a PR that proves, extends, or contradicts a node** → append to `precedents:` with
  one line on how it ended. One that became a counter-example is worth more than one that
  confirmed the rule; record it as such rather than dropping it.
- **Reading a node that calls its own failure mode silent, unenforced, or ungated** → that is a
  missing gate, not a documentation problem. Make the failure loud; then rewrite the node's
  claim rather than appending to it, and delete regression tests the gate made impossible.
- **Touching `AGENTS.md`, `docs/rules/`, `docs/wire-facts/` or `.claude/skills/`** →
  `just rules-check` before the PR.

## Quick Commands

The pre-PR gate, in full — see
[pre-PR checks](docs/rules/workflow/pre-pr-checks.md) for what each one catches and which of
them CI does *not* run:

```bash
# Format code
cargo fmt

# Clippy, one run per feature configuration.
# `--features sync` alone keeps the default async client on; use
# --no-default-features for the genuine sync-only build.
# See docs/rules/parity/feature-matrix.md.
cargo clippy --all-targets -- -D warnings
cargo clippy --all-targets --no-default-features --features sync -- -D warnings
cargo clippy --all-targets --all-features -- -D warnings

# Rustdoc intra-doc links — `cargo test --doc` misses these (CI also runs them).
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --no-default-features --features sync
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features

# Run all tests (one leg per feature configuration)
just test

# Examples are a caller surface `just test` never compiles
cargo build --examples
cargo build --examples --no-default-features --features sync
cargo build --examples --all-features

# Changelog entry present; run after committing. Expected to fail for internal-only
# work, which takes the `no-changelog` label. See docs/rules/docs/changelog-entry.md.
just changelog-check
```

Situational — run when the change touches the matching surface:

```bash
# Wire surfaces: integration crates are outside default-members, so every
# other gate skips them. See docs/rules/workflow/integration-crate-builds.md.
cargo build -p ibapi-integration-sync  --tests
cargo build -p ibapi-integration-async --tests
cargo clippy -p ibapi-integration-sync  --tests -- -D warnings
cargo clippy -p ibapi-integration-async --tests -- -D warnings

# Rule graph, index and link check; scope in the tools/check-rules-graph.sh header
just rules-check

# Coverage report, nightly-only. See docs/rules/testing/coverage-floor.md.
just cover
```

## Connection Settings

When running examples or tests:
- **IB Gateway Paper Trading**: 127.0.0.1:4002 (recommended)
- **IB Gateway Live Trading**: 127.0.0.1:4001
- **TWS Paper Trading**: 127.0.0.1:7497
- **TWS Live Trading**: 127.0.0.1:7496

## Environment Variables

```bash
# Set log level
RUST_LOG=debug cargo run --example <example_name>

# Record TWS messages for debugging (parsed messages, re-framed)
IBAPI_RECORDING_DIR=/tmp/tws-messages cargo run --example <example_name>

# Capture the raw inbound stream, length prefixes intact. The only tool that
# can diagnose a framing desync — the recorder above discards the prefix.
# Walk a capture with `cargo run --example replay_raw_capture -- <file>.bin`.
IBAPI_RAW_CAPTURE_DIR=/tmp/tws-raw cargo run --example <example_name>
```

## Git Commit Guidelines

- No "Generated with Claude Code" or similar attribution in commits or PRs
- Messages describe the technical change and its purpose
- Merge strategy follows what the branch holds; the table and the stacked-PR order are in the
  `/land` skill ([`.claude/skills/land`](.claude/skills/land/SKILL.md))
