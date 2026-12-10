---
id: library-scope
title: The library states what TWS does; the application decides what to do about it
cluster: style
status: active
triggers:
  - adding a public type that keeps state across messages, requests or orders
  - adding a tracker, matcher, ledger or state machine a consumer feeds frames into
  - a PR says "every consumer writes this" as its motivation
  - adding a timer, retry budget, grace window or polling cadence to a public API
  - reviewing a PR motivated by a downstream framework's needs
  - triaging open PRs by where their code belongs
  - adding a public item, or reviewing a PR that adds one
symbols: [Quote, account_summary_snapshots, resubscribing, between, Notice]
related: [review-claims, restrict-after-callers, narrow-reexports, param-budget, user-docs-sync]
precedents: ["#837", "#957", "#1127", "#1135", "#1262", "#1272", "#1385", "#1401", "#1408", "#1525", "#1538", "#1542", "#1595", "#1615", "#1628"]
---

A public item belongs in `ibapi` when at least one holds:

1. **It needs crate-private access**: routing, session generation, the order-id floor, the
   reconnect signal. A caller cannot build it from the public API.
2. **The crate uses it itself.** Whether to make it `pub` is then a visibility question:
   [narrow re-exports](narrow-reexports.md) and [restrict after callers](../workflow/restrict-after-callers.md).
3. **It states a wire fact with no policy**: what TWS sends, accepts, or means for one message,
   or the shape one request's replies fold into (`Notice::category`, `Quote`,
   `account_summary_snapshots`, `historical_ticks(..).between()` paging past TWS's per-request
   limit).

Anything else goes to a companion crate or the consumer, even when every consumer writes it.
That covers state spanning several requests or orders keyed by the caller's identity (per-order
trackers, fill/commission ledgers across streams, combo fill assembly), and any behavior that
rests on a timer or budget the library picks and the caller cannot set.

## Tests to apply

- **Can a caller write it from the public API alone?** If yes, condition 1 fails; it needs 2
  or 3.
- **Does it pick a number?** A polling cadence, a grace window, a wait budget. A number that
  bounds a library operation is fine when the caller can set it (`one_shot_timeout`). A number
  inside a state machine the caller feeds is policy: out.
- **How many recordings back each rule?** A row resting on one paper session, or on IB's docs
  with no capture, is a guess. In the library every consumer inherits it, and a fix breaks every
  consumer.
- **Who calls it?** A public item with no caller in the crate and no named consumer has nothing
  testing its shape; the first real user finds the wrong one after it has shipped.

The number test is about public behavior. The transport's own fixed bounds (`STARTUP_STALL`,
`MID_FRAME_STALL`) pass under condition 1: only the crate can hold them, and no caller feeds
the machine they bound.

Triage labels: `scope:library` (passes), `scope:borderline` (passes if thinned: a fixed number
made caller-settable, an uncalled piece dropped), `scope:application` (companion crate or the
consumer's framework, such as its execution engine). A `scope:borderline` PR is thinned before
it merges, not in a follow-up.

## Why

The crate is a client. Its contract is the wire: decode it, type it, route it, and say what each
message means where a probe settles it. That contract is narrow enough to verify with
`docs/wire-facts/` and fixtures. An order-management layer is not: it encodes decisions (when an
order counts as dead, how long to wait for a commission, when to reopen a stream) that differ
per application and change when TWS does. Once public, each of those decisions is a breaking
change to revise, and its tests and docs are maintained here.

"Every consumer writes this" is evidence of demand, not of placement. A companion crate serves
the same demand without binding the client's release cycle to it, and can depend on `ibapi`
for the wire facts it rests on.

Between majors the stakes rise: `main` takes no breaking changes, which park on `release/7.x` until the next one opens
([user docs sync](../docs/user-docs-sync.md)), so a public item that turns out to be policy
cannot be removed, and its built-in policy cannot change, until then. Thinning after merge
leaves a deprecated shape behind.

## Precedents

- #1127 — `Quote` folds one market data stream's ticks into a value. Caller-fed
  (`Quote::apply`), but one stream and no number: in. Being fed by the caller does not
  disqualify on its own; the line falls at several requests or orders, and at policy numbers.
- #957 — `account_summary_snapshots` folds rows into a snapshot ending at the reply's `End`
  marker, and completes a pushed update after a `quiet` window. The window is a caller-set
  parameter, which keeps it in.
- #837 — `historical_data(..).between()` picks a covering duration unit and trims bars to
  `[start, end)`: one request, a wire fact: in.
- #1262 — `historical_ticks(..).between()` pages every tick in a range across TWS's
  per-request limit: one logical request split at a wire limit: in.
- #1135 — `Client::resubscribing` reopens the caller's own request after a reconnect the crate
  observed. In under condition 1 (it needs the reconnect signal). The line runs through its
  extensions: reopening on a notice a probe recorded stays in, but timers and waits layered on
  it are policy and need a caller-settable knob or a companion crate.
- #1408 (thinned from #1315, `scope:borderline`) — reopening keep-up-to-date bars after 10182.
  #1315 added a 15-minute limit and a 30 s minimum. #1408 dropped both: the wait ends on a
  recovery TWS reports, which is the wire fact (a request sent earlier is held, and one sent while
  TWS never reports recovery goes unanswered). No knob was needed once the probe showed the timers
  bought nothing. One unprobed choice remains, kept because it fails safe: a lagged notice stream
  reopens at once (TWS holds a request sent early).
- #1272 (`scope:borderline`) — `submit_linked_orders` set `transmit` on the last order only, a
  policy that strands every order but the last when the batch is not one chain. Thinned to a
  public `submit_orders` that sends each order as built: the all-checked-before-sending preflight
  needs crate-private checks and id reservation (condition 1), and the crate's OCA and bracket
  submits call it (condition 2). The policy part became a sentence of rustdoc (#1391).
- #1385 (open, tagged `scope:application`) — `OrderEvidence` has no in-crate caller and no
  named consumer. Update this line with how it ends.
- #1401 — settling an order rejection that arrives before any status: in under condition 1,
  since only the crate knows the connection's handshake `nextValidId`, which tells an older
  order's refused modify from a new order TWS never created. The lookup it runs is the one
  `wait_for_fill` already did.
- #1525 — `Client::front_month`: in as a wire fact with no policy. TWS answers a continuous
  future's `contract_details` with IB's front contract, and IB picks the roll; the method only
  chains that answer to a lookup by id. A roll rule of the caller's own (days before expiry,
  volume) stays out: `any_month()` lists the months for it.
- #1538 — the trigger widened from trackers and timers to any added public item, for authors and
  reviewers alike, after 6.0 shipped and made a misplaced item permanent until the next major.
- #1542 (`scope:borderline`, thinned as an opt-in) — an account-wide pacer for historical
  requests. A fixed pacer would delay every caller on numbers it can't set, against a budget
  shared with connections it can't see. As `HistoricalPacer`, modeled on `RateLimiter` (#950):
  off unless installed, its numbers caller-set, clones shared across clients. It stays in under
  condition 1, since a caller cannot pace the requests inside one `between(..).fetch()`.
- #1595 — `Notice::is_hmds_no_data` made public: in under condition 2. `between(..).fetch()`
  already calls it to count an empty page, and it reads one message's code and text, with no
  policy.
- #1615 — `historical_data(..).between(..).max_requests(n)`: a number that bounds the split
  `fetch`, set by the caller and absent by default, so in. The caller cannot stop the requests
  inside one `fetch` from outside it (condition 1). The result is `Ok` with
  `HistoricalData::start` where the bars begin, as `historical_ticks(..).between().limit()`
  reports `from`.
- #1628 — `Notice::message_rate_breach_count` and a public `MESSAGE_RATE_EXCEEDED_CODE`: in under
  condition 3. The method reads the number TWS puts at the end of one error 100 and applies no
  policy; slowing down on 1 or 2 stays with the caller.
