# State machines

Interactive Brokers documents what each TWS message means, not the order TWS sends messages in,
so a client that recovers streams or tracks connectivity has to encode what TWS was seen to do.
Where this client's behavior depends on that order, the behavior is a table on this page. Each
row says what the client does on one input, and cites a recording in
[`docs/wire-facts`](wire-facts/README.md) or the probe that would settle it. A test runs every
row through the function that decides it, and fails when they disagree or when this page does not hold the table the
test renders.

Each item in an Evidence column is one of:

- a link to a heading in `docs/wire-facts`: behavior recorded on a live TWS or IB Gateway;
- `ASSUMED:` with a link to a probe in [`docs/block-issues.md`](block-issues.md#state-machines-open-assumptions):
  not yet recorded; the probe says what to run to settle it;
- `LIBRARY:` with a reason: an event the library itself produces, or a choice that makes no claim
  about TWS.

An input no row covers gets the code's default and logs nothing. When TWS sends something this
page does not describe, report it in an issue with the notices around it: it is the next
recording, and the next row.

## Resubscribing after 10182

[`Client::resubscribing`](https://docs.rs/ibapi/latest/ibapi/client/struct.Client.html#method.resubscribing)
keeps a stream open across a lost connection, and for keep-up-to-date historical bars across a
10182 "Failed to request live updates (disconnected)". TWS sends 10182 when the request's
historical-data (HMDS) farm breaks and never serves that request again. The wrapper reopens
once TWS reports it has recovered, with no timer; a reopen that comes early is harmless,
since TWS holds a new request rather than refusing it. It yields `Gap::LiveUpdatesLost` before the new request's first item,
or `Gap::Reconnected` when a reconnect killed the old request.

The loop has four states: opening a request, reading it, waiting for a recovery after a 10182,
and done. `src/subscriptions/resubscribe.rs` makes each decision in one place, shared by the sync
iterator and the async stream. The decision that rests on TWS behavior is when to reopen. The
wrapper records [`LinkState`](#link-state)'s `session` and `epoch` when it opens the request, and
after a 10182 reads the link state again on each notice: a changed `session` reopens behind
`Gap::Reconnected`; a changed `epoch` (a 1101 or 1102), or no HMDS farm `Broken` other than those
already broken at the open, reopens behind `Gap::LiveUpdatesLost`. Both simplifications (a farm
broken before the open, an 1102 before the break) err toward an early reopen, which TWS holds. The 10182 comes just after its farm's 2105, so the state shows that farm
broken when the wrapper reads the 10182, unless it is back already. Each row below lists
the link events up to the wrapper's look, and whether it reopens (table in
`farm_recovery_tests.rs`). Farm names are the samples the test uses; the request's own farm can't
be known from the 10182.

| Case | Link events (the request opened before the first, unless listed) | Next | Evidence |
| --- | --- | --- | --- |
| farm broke, nothing since | 2105 cashhmds | wait | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| farm broke and came back | 2105 cashhmds, 2106 cashhmds | reopen behind `Gap::LiveUpdatesLost` | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held)<br>[Keep-up-to-date bars after an internet cut](wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut) |
| 10182 with no HMDS farm broken in the link state | none | reopen behind `Gap::LiveUpdatesLost` | [Keep-up-to-date bars after an internet cut](wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut)<br>[Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| one of two broken farms back | 2105 cashhmds, 2105 ushmds, 2106 ushmds | wait | LIBRARY: the request's farm can't be known, so every broken HMDS farm is waited for |
| both broken farms back | 2105 cashhmds, 2105 ushmds, 2106 ushmds, 2106 cashhmds | reopen behind `Gap::LiveUpdatesLost` | [Keep-up-to-date bars after an internet cut](wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut) |
| broken farm went inactive (available on demand) | 2105 cashhmds, 2107 cashhmds | reopen behind `Gap::LiveUpdatesLost` | ASSUMED: [A broken HMDS farm that goes inactive (2107) instead of OK](block-issues.md#a-broken-hmds-farm-that-goes-inactive-2107-instead-of-ok) |
| 1102 while a farm is still broken (TWS holds the new request until it returns) | 2105 cashhmds, 1100, 1102 | reopen behind `Gap::LiveUpdatesLost` | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held)<br>[Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| 1101 | 2105 cashhmds, 1100, 1101 | reopen behind `Gap::LiveUpdatesLost` | ASSUMED: [Keep-up-to-date bars ended by 10182, then a 1101](block-issues.md#keep-up-to-date-bars-ended-by-10182-then-a-1101) |
| an 1102 before the request was opened is not a recovery | 1100, 1102, request opened, 2105 cashhmds | wait | LIBRARY: only a restore after the request was opened counts |
| an earlier recovery does not cover a later break | 2105 euhmds, 2106 euhmds, 2105 cashhmds | wait | LIBRARY: a farm's OK counts only for the farm it names |
| an 1102 after the open counts, even before the break (TWS holds the early reopen) | 1100, 1102, 2105 cashhmds | reopen behind `Gap::LiveUpdatesLost` | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| a farm broken before the open is not waited for (TWS holds the early reopen) | 2105 euhmds, request opened, 2105 cashhmds, 2106 cashhmds | reopen behind `Gap::LiveUpdatesLost` | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>[Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| a farm broken before the open, and the request's farm still broken | 2105 euhmds, request opened, 2105 cashhmds | wait | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| the link lost is not a recovery | 2105 cashhmds, 1100 | wait | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| a market data farm's OK is not an HMDS recovery | 2105 cashhmds, 2104 cashfarm | wait | [Data-farm notices](wire-facts/protocol.md#data-farm-notices)<br>[Keep-up-to-date bars after an internet cut](wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut) |
| connection lost: reopen with a gap | 2105 cashhmds, connection lost | reopen behind `Gap::Reconnected` | LIBRARY: the request died with the old session |

## Cancel replies

[`Notice::cancel_reply()`](https://docs.rs/ibapi/latest/ibapi/struct.Notice.html#method.cancel_reply)
returns a [`CancelReply`](https://docs.rs/ibapi/latest/ibapi/enum.CancelReply.html) for a notice
that answers a cancel: what that one notice says about the order. The codes say less than they
seem. A 161 follows a cancel that ended the order as well as one that changed nothing, and a 10148
names the order's state only in its text. What became of the order can need the order's status
updates too: a Cancelled status ends the order, a 161 alone is inconclusive, and a reply to one
cancel can reach another cancel's subscription. Some cancels get no notice at all, and a status is
the answer: `Filled` when a fill overtook the cancel, `ApiCancelled` for an order TWS never
acknowledged, `Inactive` for one TWS rejected while the cancel was pending
([A fill overtakes a cancel](wire-facts/orders.md#a-fill-overtakes-a-cancel)). An `ApiCancelled`
status with perm id 0 does not prove that TWS will never work the order
([TWS can work an order after its cancel drew `ApiCancelled`](wire-facts/orders.md#tws-can-work-an-order-after-its-cancel-drew-apicancelled)). The
[`cancel_order`](https://docs.rs/ibapi/latest/ibapi/client/struct.Client.html#method.cancel_order)
subscription ends on such a status, so a 10148 "state: Filled" that follows a fill is not yielded
on it; after a `Cancelled` status the subscription ends on the 202 that follows. Read the order
lists before treating a 10147 as an order never created: TWS server 228 answered it for
finished orders too (1 of 4 at 10 s after the `Cancelled` and all from 15 s; for fills, from 48 s),
on the same connection or a new one, and a contributor reports it for a finished order on IB Gateway. A held order is in no list, so an
unlisted order may still be held.

This is a classifier, not a machine, so the table has no states: each row is a notice's code and
text, and the reply `cancel_reply` returns for it (table in `notice_tests.rs`). The rows are
samples, the texts TWS sent and the edge cases of the 10148 text, not every input. A test runs
each row through `cancel_reply`, and a row marked as TWS sent it must have its text recorded under
a cited wire fact.

| Code | Text | As TWS sent it | Reply | Evidence |
| --- | --- | --- | --- | --- |
| 202 | Order Canceled - reason:Order was discarded. | yes | `Cancelled { discarded: true }` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)<br>[`transmit` absent means held](wire-facts/orders.md#transmit-absent-means-held)<br>[Orders TWS discards (461 and 10311)](wire-facts/orders.md#orders-tws-discards-461-and-10311) |
| 202 | Order Canceled - reason: | yes | `Cancelled { discarded: false }` | [161 after a discard, and a cancel while one is in flight](wire-facts/orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight) |
| 10147 | OrderId 52 that needs to be cancelled is not found. | yes | `NotFound` | [Cancel refusals](wire-facts/orders.md#cancel-refusals)<br>[Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104)<br>[Cancel from a new connection of an order finished on an earlier one](wire-facts/orders.md#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one)<br>ASSUMED: [cancel from a new connection an order filled on an earlier one (TWS and Gateway), and on Gateway one cancelled on an earlier one](block-issues.md#cancel-from-a-new-connection-an-order-filled-on-an-earlier-one-tws-and-gateway-and-on-gateway-one-cancelled-on-an-earlier-one) |
| 10147 | OrderId 3 that needs to be cancelled is not found. | yes | `NotFound` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release) |
| 10148 | OrderId 1 that needs to be cancelled cannot be cancelled, state: Filled. | yes | `InState { state: Some(Filled) }` | [Cancel refusals](wire-facts/orders.md#cancel-refusals) |
| 10148 | OrderId 1 that needs to be cancelled cannot be cancelled, state: Cancelled. | yes | `InState { state: Some(Cancelled) }` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)<br>[Cancel from a new connection of an order finished on an earlier one](wire-facts/orders.md#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one) |
| 10148 | OrderId 5 that needs to be cancelled cannot be cancelled, state: PendingCancel. | yes | `InState { state: Some(PendingCancel) }` | [161 after a discard, and a cancel while one is in flight](wire-facts/orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight)<br>[`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels) |
| 161 | Cancel attempted when order is not in a cancellable state.  Order permId =1567012359 | yes | `Inconclusive` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)<br>[161 after a discard, and a cancel while one is in flight](wire-facts/orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight)<br>[`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels) |
| 10363 | Non-ASCII symbol in field CancelOrderRequest.orderCancel.extOperator | no | none: not a cancel reply | [`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels) |
| 10363 | Non-ASCII symbol in field PlaceOrderRequest.order.extOperator | yes | none: not a cancel reply | [`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels) |
| 10242 | Fractional-sized order cannot be modified via API. | no | none: not a cancel reply | [Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working) |
| 10148 | OrderId 1 that needs to be cancelled cannot be cancelled, state: Filled. Order permId =1 | no | `InState { state: Some(Filled) }` | LIBRARY: the state is the word after "state:" |
| 10148 | OrderId 1 that needs to be cancelled cannot be cancelled, state: Frozen. | no | `InState { state: Some(Unknown("Frozen")) }` | LIBRARY: a state the crate does not know is kept as Unknown |
| 10148 | Order 1 cannot be cancelled. | no | `InState { state: None }` | LIBRARY: a text with no state |

## Link state

[`Client::link_state()`](https://docs.rs/ibapi/latest/ibapi/client/struct.Client.html#method.link_state)
returns a [`LinkState`](https://docs.rs/ibapi/latest/ibapi/notices/struct.LinkState.html): TWS's
link to IB as a [`TwsLink`](https://docs.rs/ibapi/latest/ibapi/notices/enum.TwsLink.html) (`Up`,
`Lost { since }` or `Unknown { since }`), the last status of each data farm this session, and
three counters: `epoch` (1101s and 1102s seen), `data_losses` (1101s seen) and `session`
(connections lost). TWS sends 1100 when its link to IB is lost (2110 to a session that connects
during the outage), 1101 or 1102 when it is back, and a farm notice when a data farm breaks,
recovers, connects or goes idle. It sends nothing while the link is up, so a healthy session stays
`Unknown`. The client applies each notice before the notice stream delivers it.

[`Client::restored_outages()`](https://docs.rs/ibapi/latest/ibapi/client/struct.Client.html#method.restored_outages)
reads `RestoredOutages::socket` and `count` under one lock. The count advances when a
1101 or 1102 follows a loss reported by 1100 or 2110 on the same API socket. Repeated 1100s
during a loss count as one outage. A lone restore notice still advances `epoch`.

Compare readings on the same client. A higher count for the same socket generation marks a
completed outage. A different generation marks a socket change, and the count belongs to that
generation. The transport clears the pending loss and count when it reports a drop or opens
a socket. The generation also advances when a reconnect retries a failed handshake, while
`LinkState::session` counts the resets that end requests.

The loss and restore sequence, including repeated 1100s, is recorded in
[Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume).

The machine is `LinkMachine::step` in `src/transport/link_state.rs`, and its tables live in
`link_state_tests.rs`. It has two independent parts: the link table decides `tws` and the
counters from the link and the event, and the farm table decides a farm's status from its kind,
its status and a farm notice. A test runs every input of each (27 link inputs, 38 farm inputs)
through `step`: every input is exactly one row, and the whole state after the step, and the spec
gap logged, are compared.

The link table's columns: `tws` before the event; the event: a notice, the client opening a
socket to TWS before the handshake (on the connect and on every reconnect attempt), or a lost
connection. Then gives what changes in `LinkState` and `RestoredOutages`.

A 1101 or 1102 while the link is up means the 1100 was missed or never sent. The machine still
applies the notice, since the link is up and a 1101 still counts as data lost, and logs a warning
in this shape:

```text
spec gap: link state: state <state>, event <event>
```

A session that connects during an outage gets no 1100: TWS sends 2110 in its handshake, then the
same 1102 as the older sessions at the restore. `Unknown` and a 1100 still holds for a session's
own first outage, but a session that connects mid-outage leaves `Unknown` on the 2110. A 2110 on a
session whose link a notice already reported has not been seen: `Lost` keeps its first `since`,
and `Up` goes to `Lost` with a spec gap.

| Link | Event | Then | Evidence |
| --- | --- | --- | --- |
| Up | 1100 (link lost) | `tws` Lost since now | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| Unknown | 1100 (link lost) | `tws` Lost since now | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| Lost | 1100 (link lost) | nothing changes | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| Lost | 1102 (restored, data kept) | `tws` Up; `epoch` + 1; `RestoredOutages::count` + 1 | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| Unknown | 1102 (restored, data kept) | `tws` Up; `epoch` + 1 | ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Up | 1102 (restored, data kept) | `epoch` + 1; logs a spec gap | ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Lost | 1101 (restored, data lost) | `tws` Up; `epoch` + 1; `data_losses` + 1; `RestoredOutages::count` + 1 | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101) |
| Unknown | 1101 (restored, data lost) | `tws` Up; `epoch` + 1; `data_losses` + 1 | ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101)<br>ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Up | 1101 (restored, data lost) | `epoch` + 1; `data_losses` + 1; logs a spec gap | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101)<br>ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Unknown | 2110 | `tws` Lost since now | [A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage) |
| Lost | 2110 | nothing changes | ASSUMED: [a 2110 on a session whose link a notice already reported](block-issues.md#a-2110-on-a-session-whose-link-a-notice-already-reported) |
| Up | 2110 | `tws` Lost since now; logs a spec gap | ASSUMED: [a 2110 on a session whose link a notice already reported](block-issues.md#a-2110-on-a-session-whose-link-a-notice-already-reported) |
| any | 1300 | nothing changes | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [a 1300 during an outage or a TWS restart](block-issues.md#a-1300-during-an-outage-or-a-tws-restart) |
| any | any other notice | nothing changes | LIBRARY: the machine reads 1100, 1101, 1102, 2110 and the farm codes only |
| any | a farm notice | the farm table applies | LIBRARY: a farm notice changes only its farm's status; see the farm table |
| Up, Unknown | connection lost | `tws` Unknown since now; every farm forgotten; `session` + 1; `RestoredOutages::socket` + 1; `RestoredOutages::count` reset | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| Lost | connection lost | `tws` Unknown since now; every farm forgotten; `session` + 1; `RestoredOutages::socket` + 1; `RestoredOutages::count` reset | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [an outage that drops the API socket](block-issues.md#an-outage-that-drops-the-api-socket) |
| Unknown | socket opened | `tws` Unknown since now; every farm forgotten; `RestoredOutages::socket` + 1; `RestoredOutages::count` reset | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| Up, Lost | socket opened | `tws` Unknown since now; every farm forgotten; `RestoredOutages::socket` + 1; `RestoredOutages::count` reset | LIBRARY: a connect or reconnect attempt failed in its handshake after TWS sent notices, and the next attempt opens a socket |

The farm table's columns: the kind of the farm the notice names, its last status this session,
and the status the notice reports. Which statuses a kind can have comes from its notice codes. A
farm is found by kind and name, so other farms, and the link, are not columns: no row depends on
them. The farm list in a 1102 is not read.

| Farm kind | Farm before | Notice | Then | Evidence |
| --- | --- | --- | --- | --- |
| market data, sec-def | not reported | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| market data, sec-def | not reported | farm broken | the farm takes the notice's status | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| market data | not reported | farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| market data | not reported | farm connecting | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| market data, sec-def | OK | farm broken | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| market data | OK | farm inactive | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| market data | OK | farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| market data, sec-def | broken | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices)<br>[Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| market data | broken | farm inactive | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| market data | broken | farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| market data | inactive | farm OK, farm broken, farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| market data | connecting | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| market data | connecting | farm broken, farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| market data | inactive | farm inactive | nothing changes | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| market data, sec-def | OK | farm OK | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| market data, sec-def | broken | farm broken | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| market data | connecting | farm connecting | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| historical data | not reported | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| historical data | not reported | farm broken | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| historical data | OK | farm broken | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| historical data | not reported, OK | farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| historical data | OK | farm OK | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| historical data | broken | farm OK | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| historical data | broken | farm broken | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| historical data | broken | farm inactive | the farm takes the notice's status | ASSUMED: [a broken HMDS farm that goes inactive (2107) instead of OK](block-issues.md#a-broken-hmds-farm-that-goes-inactive-2107-instead-of-ok) |
| historical data | inactive | farm broken | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| historical data | inactive | farm OK | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| historical data | inactive | farm inactive | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |

## First connect while TWS restarts

[`ClientBuilder::connect_retry_for`](https://docs.rs/ibapi/latest/ibapi/client/struct.ClientBuilder.html#method.connect_retry_for)
(and the [blocking builder's](https://docs.rs/ibapi/latest/ibapi/client/blocking/struct.ClientBuilder.html#method.connect_retry_for))
retries the first connect while TWS turns it away as a restarting TWS did: a refused port, a
reset handshake, and notice 10141 ("Paper trading disclaimer must first be accepted for API
connection."). A caller gets a connected client, or the error that ended the retry. This is a
policy rather than a machine: after each failed attempt, `ConnectRetry::delay` in
`src/connection/common.rs` gives the wait before the next attempt, or the error to fail with.
Waits follow the reconnect's backoff (1, 2, 3, 5 s ... up to 30 s), the last cut so the last
attempt starts as the budget ends; each attempt runs to its own limits, and both clients return
the same error.

The handshake itself, with or without the retry, ends with `Error::PaperDisclaimerNotAccepted`
when TWS sends 10141, as it ends with `Error::ClientIdInUse` on 326: TWS resets the socket after
either, and the reset says less than the notice. So the policy reads the error alone. Only a
paper account sends 10141; a paper TWS restart has shown it for under 15 s, and after a weekend
restart until a person accepted the disclaimer ([A paper TWS waiting at its disclaimer after a
restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)). A
client cannot tell those two apart, so the budget decides; when it ends on a 10141, that is the
error.

Unlike the machines above, this table does not cover every input: its rows are samples of the
policy (each kind of error, and the budget's edges), and a test runs each row through `delay`
(table in `common_tests.rs`). The retry loops are tested on a fake clock (blocking) and a paused
clock (async).

| Attempt failed with | Seconds since the first attempt (budget 10 s) | Then | Evidence |
| --- | --- | --- | --- |
| port refused (also TWS not running) | 0 | wait 1 s, try again | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)<br>[A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)<br>[A paper TWS restart that refuses the port, then connects](wire-facts/protocol.md#a-paper-tws-restart-that-refuses-the-port-then-connects) |
| reset in the handshake | 0 | wait 1 s, try again | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)<br>ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| the reset met on a write | 0 | wait 1 s, try again | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| a broken socket (the async socket after a write the reset cut off) | 0 | wait 1 s, try again | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| paper disclaimer not accepted (10141) | 0 | wait 1 s, try again | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)<br>[A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart) |
| another notice | 0 | fail with the error | LIBRARY: only 10141 was seen from a restarting TWS |
| handshake closed | 0 | fail with the error | ASSUMED: [connect to TWS with its API disabled, and from a host it does not trust, and record each error](block-issues.md#connect-to-tws-with-its-api-disabled-and-from-a-host-it-does-not-trust-and-record-each-error) |
| end of file after the handshake ack | 0 | fail with the error | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| connection aborted | 0 | fail with the error | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| client id in use (326) | 0 | fail with the error | [Duplicate client id (326)](wire-facts/protocol.md#duplicate-client-id-326) |
| bad address | 0 | fail with the error | LIBRARY: waiting does not fix it |
| no startup reply in time | 0 | fail with the error | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| port refused, wait ends at the budget | 9 | wait 1 s, try again | LIBRARY: the budget bounds when attempts start |
| port refused, last wait cut to the budget | 9.5 | wait 0.5 s, try again | [A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)<br>LIBRARY: the last attempt starts as the budget ends, and runs to its own limits |
| port refused, no budget left | 10 | fail with the error | LIBRARY: the budget is spent; the error is the last attempt's |
| paper disclaimer not accepted, no budget left | 10 | fail with the error | [A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)<br>LIBRARY: the budget is spent; the error is the last attempt's |

