---
id: restrict-after-callers
title: Modernize callers first, add the restriction second
cluster: workflow
status: active
triggers:
  - adding #[non_exhaustive], #[must_use], or removing a Default impl
  - removing or renaming a pub field
  - narrowing a pub item to pub(crate)
  - a plan says a narrowing is "transparent" to callers
symbols: [non_exhaustive, must_use, private_interfaces, pub(crate)]
related: [integration-crate-builds, modernize-touched-modules, floor-ratchet-splits]
precedents: ["#547", "#548", "#581", "#665", "#1081", "#1232", "#1234", "#1251", "#1317", "#1463", "#1464", "#1462", "#1503"]
---

A PR that adds a compile-time restriction to a public type — `#[non_exhaustive]`, `#[must_use]`,
a removed `Default`, a removed or renamed `pub` field — splits in two:

- **PR-A** — migrate every caller to an alternative that is already green today.
- **PR-B** — add the restriction.

Both keep the workspace green, and PR-B stays small enough to review as a policy decision.
Skip the split only when the caller fix is mechanical noise (`let _ = ...` on nine callsites).

Callers include `examples/`, `README.md`, `docs/*.md`, and the
[integration crates](integration-crate-builds.md), which `cargo clippy --all-targets` never sees.
[Floor-ratchet splits](../wire/floor-ratchet-splits.md) is the same shape applied to proto floor
ratchets.

## `pub` → `pub(crate)` narrowings

"Transparent, internal callsites already use crate-local paths" reliably underestimates the
work: it says nothing about the *other* public surfaces that mention the type. Before scoping,
grep for it in:

1. **`Error` variant payloads** — the variant is public, the payload is not; rustc fires
   `private_interfaces`. Remedy: payload becomes `String`, plus a constructor taking `&T`
   (`Error::unexpected_response(&ResponseMessage)`).
2. **Public trait method signatures** — same lint, repeated on every impl. Seal the trait if
   you can; `TickDecoder` instead carried `#[allow(private_interfaces)]` on the trait and each
   impl (#581) until it became crate-private with `TickSubscription`'s removal (#1317).
3. **Public fn arguments and return types.**
4. **Public struct field types.**

Then expect `dead_code`: once the type is `pub(crate)`, any method without an in-crate caller
trips `-D warnings`.

## A restriction can be wrong even when it lands cleanly

`#[non_exhaustive]` takes exhaustive matching and struct-literal construction away from callers
permanently. Justify each application; one added "for headroom" is the likeliest to be reverted.

The deciding question: **where does an unrecognized input land?** If it maps to `None` or an
`Unknown` / `Other` variant, the set is closed from the caller's side however the wire grows,
and the attribute only forces a dead `_` arm. `ConnectivityStatus::from_code` returns `None` for
unknown codes, so `ConnectivityStatus` stays exhaustive (#689) though its sibling
`NoticeCategory` is not. Sibling consistency is not a reason.

On a struct, the reason is a field still to come: one TWS sends that the decoder drops. It
counts only if the field carries data a caller can use. Check the proto comment, and on a doubt
check a live gateway: a field documented as internal use only, or one that arrives empty, is
headroom (#1234). Probe the named fields *before* applying the attribute: of those #1232 named, a later
probe found only the event-contract strings worth decoding, and they fit in the same major
(#1251).

## Precedents

- #547 → #548 — the canonical split. #547 moved 15 example sites and a README snippet to the
  typed `Contract` constructors; #548 added `#[non_exhaustive]` to `Contract`, revived
  `ContractBuilder` as the escape hatch, and added `setter_parity_with_contract_fields`, which
  destructures every `Contract` field so a field without a setter fails to compile.
- #665 — **removed that `#[non_exhaustive]`.** Once fields were strongly typed (`Symbol`,
  `Exchange`, `Currency`, `Option<OptionRight>`), the mistakes it guarded already failed to
  compile. The split was right; the restriction was not. Its `compile_fail` guard went with it (the two
  remaining guard a typestate builder and an id type, #845, per
  [pin compile_fail codes](../testing/pin-compile-fail-codes.md));
  `setter_parity_with_contract_fields` survives.
- #581 — narrowing `ResponseMessage` to `pub(crate)`, planned as transparent, surfaced five
  `private_interfaces` warnings (`TickDecoder::decode`, three impls, `Error::UnexpectedResponse`)
  plus five `dead_code` warnings mid-flight.
- #689 — `ConnectivityStatus` left exhaustive; the plan had defaulted to `#[non_exhaustive]` to
  match `NoticeCategory`.
- #1081 — removed `#[non_exhaustive]` from `ExecutionFilterSide`, `OptionRight`, `LegAction`:
  closed TWS vocabularies; the one stated reason (on `ExecutionFilterSide`) was headroom.
- #1232 — `#[non_exhaustive]` on `ContractDetails`, `ScannerData` and
  `TickRequestParameters`, each with fields TWS sends that the decoder drops. It was first
  applied to twelve output structs; review cut it to the three with a named missing field, since
  the rest were headroom. The attribute makes only *adding* fields non-breaking: a field type
  change (`f64` → `Option<f64>`) breaks callers either way, so it is no reason to apply one. No
  outside caller built these types, so there was no PR-A; doctests were the only casualties.
- #1234 — partial counter-example to #1232: `ScannerData`'s named fields (`distance`,
  `benchmark`, `projection`) are documented in the proto as internal use only or always empty,
  and a live probe of stock and bond scans found all three absent
  (`docs/wire-facts/scanner.md`), so none would be added. The attribute was removed before
  6.0 shipped. The C# client forwards the three anyway, so C# passing a field along is not
  evidence that it carries data.
- #1251 — #1232 fully reversed before 6.0 shipped. A live probe of five contract types
  found `minAlgoSize` `"0"` on every row and the precision fields only on AAPL, as a step finer
  than its `minTick` and `minSize` with no documented meaning (`docs/wire-facts/contracts.md`).
  The event-contract strings did carry data and were added in 6.0 directly, so nothing was left
  to come and the attribute came off `ContractDetails` and `TickRequestParameters`. Probe the
  named fields before applying the attribute, not after.
- #1463 — `orders::builder::{Quantity, Price}` narrowed to `pub(crate)` with no
  `private_interfaces` fallout: no public fn, field, trait or `Error` payload named them. The
  only other public surface was the `ValidationError` rustdoc citing `Quantity::new`.
- #1464 — `#[non_exhaustive]` on `subscriptions::Gap` and `IncomingMessages`, in one PR with
  no PR-A: the caller fixes were a few `match` arms (two doctests, two examples, two `docs/`
  snippets) and one import, the mechanical-noise exception. `Gap` qualified because the crate
  produces every variant and every arm is the same resync, so a `_` arm costs a caller nothing;
  `Gap::LiveUpdatesLost` had already broken the documented exhaustive match. `IncomingMessages`
  qualified because supporting a new TWS message adds a variant; unknown ids already decode as
  `NotValid`, so the set only grows across releases.
- #1462 — follow-up to #1251: the pre-6.0 API review (#1443) added `min_algo_size` and the
  two precision fields to `ContractDetails`, and the precisions to `TickRequestParameters`, as
  `Option<f64>`, though the probe had not settled what they mean.
- #1503 — finished the #547/#548 arc: removed `ContractBuilder::{stock, option, futures,
  continuous_futures, crypto}`, which duplicated the typed `Contract` constructors with three
  same-typed string arguments. #547 had already moved the callers, so only rustdoc and tests
  needed migrating.
