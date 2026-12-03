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
once the notices say TWS has recovered, with no timer; a reopen that comes early is harmless,
since TWS holds a new request rather than refusing it. It yields `Gap::LiveUpdatesLost` before the new request's first item,
or `Gap::Reconnected` when a reconnect killed the old request.

The loop has four states: opening a request, reading it, waiting for a recovery after a 10182,
and done. `src/subscriptions/resubscribe.rs` makes each decision in one place, shared by the sync
iterator and the async stream. The decision that rests on TWS behavior is when to reopen: each
row below is a sequence of notices read since the request was opened (from the client's notice
stream; the HMDS farm's 2105 comes just before the 10182), and whether the wrapper reopens (table in `farm_recovery_tests.rs`). Farm names are the samples the
test uses; the request's own farm can't be known from the 10182.

| Case | Notices since the request was opened | Next | Evidence |
| --- | --- | --- | --- |
| nothing seen | none | wait | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| farm broke, nothing since | 2105 cashhmds | wait | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| farm broke and came back | 2105 cashhmds, 2106 cashhmds | reopen behind `Gap::LiveUpdatesLost` | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held)<br>[Keep-up-to-date bars after an internet cut](wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut) |
| one of two broken farms back | 2105 cashhmds, 2105 ushmds, 2106 ushmds | wait | LIBRARY: the request's farm can't be known, so every broken HMDS farm is waited for |
| both broken farms back | 2105 cashhmds, 2105 ushmds, 2106 ushmds, 2106 cashhmds | reopen behind `Gap::LiveUpdatesLost` | [Keep-up-to-date bars after an internet cut](wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut) |
| broken farm went inactive (available on demand) | 2105 cashhmds, 2107 cashhmds | reopen behind `Gap::LiveUpdatesLost` | ASSUMED: [A broken HMDS farm that goes inactive (2107) instead of OK](block-issues.md#a-broken-hmds-farm-that-goes-inactive-2107-instead-of-ok) |
| 1102 while a farm is still broken (TWS holds the new request until it returns) | 2105 cashhmds, 1102 | reopen behind `Gap::LiveUpdatesLost` | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held)<br>[Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| 1101 | 2105 cashhmds, 1101 | reopen behind `Gap::LiveUpdatesLost` | ASSUMED: [Keep-up-to-date bars ended by 10182, then a 1101](block-issues.md#keep-up-to-date-bars-ended-by-10182-then-a-1101) |
| an earlier recovery does not cover a later break | 2105 euhmds, 2106 euhmds, 2105 cashhmds | wait | LIBRARY: only a recovery after the last break counts |
| an earlier recovery does not survive a later 1100 | 2106 euhmds, 1100 | wait | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| a market data farm's OK is not an HMDS recovery | 2105 cashhmds, 2104 cashfarm | wait | [Data-farm notices](wire-facts/protocol.md#data-farm-notices)<br>[Keep-up-to-date bars after an internet cut](wire-facts/market-data.md#keep-up-to-date-bars-after-an-internet-cut) |
| notices dropped: the recovery may have been one of them | 2105 cashhmds, `Gap::Lagged { skipped: 3 }` | reopen behind `Gap::LiveUpdatesLost` | [Historical requests sent during an internet cut are held](wire-facts/market-data.md#historical-requests-sent-during-an-internet-cut-are-held) |
| reconnected: reopen with a gap | 2105 cashhmds, `Gap::Reconnected` | reopen behind `Gap::Reconnected` | LIBRARY: the request died with the old session |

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
([A fill overtakes a cancel](wire-facts/orders.md#a-fill-overtakes-a-cancel)). The
[`cancel_order`](https://docs.rs/ibapi/latest/ibapi/client/struct.Client.html#method.cancel_order)
subscription ends on such a status, so a 10148 "state: Filled" that follows a fill is not yielded
on it; after a `Cancelled` status the subscription ends on the 202 that follows. On IB
Gateway, read the order lists before treating a 10147
as an order never created; a held order is in no list, so an unlisted order may still be held.

This is a classifier, not a machine, so the table has no states: each row is a notice's code and
text, and the reply `cancel_reply` returns for it (table in `notice_tests.rs`). The rows are
samples, the texts TWS sent and the edge cases of the 10148 text, not every input. A test runs
each row through `cancel_reply`, and a row marked as TWS sent it must have its text recorded under
a cited wire fact.

| Code | Text | As TWS sent it | Reply | Evidence |
| --- | --- | --- | --- | --- |
| 202 | Order Canceled - reason:Order was discarded. | yes | `Cancelled { discarded: true }` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)<br>[`transmit` absent means held](wire-facts/orders.md#transmit-absent-means-held)<br>[Orders TWS discards (461 and 10311)](wire-facts/orders.md#orders-tws-discards-461-and-10311) |
| 202 | Order Canceled - reason: | yes | `Cancelled { discarded: false }` | [161 after a discard, and a cancel while one is in flight](wire-facts/orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight) |
| 10147 | OrderId 52 that needs to be cancelled is not found. | yes | `NotFound` | [Cancel refusals](wire-facts/orders.md#cancel-refusals)<br>[Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104)<br>ASSUMED: [cancel from a new connection an order filled on an earlier one (TWS and Gateway), and on Gateway one cancelled on an earlier one](block-issues.md#cancel-from-a-new-connection-an-order-filled-on-an-earlier-one-tws-and-gateway-and-on-gateway-one-cancelled-on-an-earlier-one) |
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

The machine is `LinkMachine::step` in `src/transport/link_state.rs`, and its table lives in
`link_state_tests.rs`. A test runs all 1608 reachable inputs through `step`: every input is
exactly one row, and the whole state after the step, and the spec gap logged, are compared.

The columns: `tws` before the event; the kind and last status of the farm a farm notice reports on;
the event: a notice, the client opening a socket to TWS before the handshake (on the connect and on
every reconnect), or a lost connection. Which statuses a farm kind can have comes from its notice
codes. Whether the farm is named, and other farms, are not columns: no row depends on them. Then
gives what changes, in `LinkState` fields.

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

| Link | Farm kind | Farm before | Event | Then | Evidence |
| --- | --- | --- | --- | --- | --- |
| Up | any | any | 1100 (link lost) | `tws` Lost since now | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| Unknown | any | any | 1100 (link lost) | `tws` Lost since now | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>[A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage) |
| Lost | any | any | 1100 (link lost) | nothing changes | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| Lost | any | any | 1102 (restored, data kept) | `tws` Up; `epoch` + 1 | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| Unknown | any | any | 1102 (restored, data kept) | `tws` Up; `epoch` + 1 | [A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage) |
| Up | any | any | 1102 (restored, data kept) | `epoch` + 1; logs a spec gap | ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Lost | any | any | 1101 (restored, data lost) | `tws` Up; `epoch` + 1; `data_losses` + 1 | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101) |
| Unknown | any | any | 1101 (restored, data lost) | `tws` Up; `epoch` + 1; `data_losses` + 1 | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>[A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101) |
| Up | any | any | 1101 (restored, data lost) | `epoch` + 1; `data_losses` + 1; logs a spec gap | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101)<br>ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Unknown | any | any | 2110 | `tws` Lost since now | [A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage) |
| Lost | any | any | 2110 | nothing changes | ASSUMED: [a 2110 on a session whose link a notice already reported](block-issues.md#a-2110-on-a-session-whose-link-a-notice-already-reported) |
| Up | any | any | 2110 | `tws` Lost since now; logs a spec gap | ASSUMED: [a 2110 on a session whose link a notice already reported](block-issues.md#a-2110-on-a-session-whose-link-a-notice-already-reported) |
| any | any | any | 1300 | nothing changes | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [a 1300 during an outage or a TWS restart](block-issues.md#a-1300-during-an-outage-or-a-tws-restart) |
| any | any | any | any other notice | nothing changes | LIBRARY: the machine reads 1100, 1101, 1102, 2110 and the farm codes only |
| Up, Unknown | any | any | connection lost | `tws` Unknown since now; every farm forgotten; `session` + 1 | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| Lost | any | any | connection lost | `tws` Unknown since now; every farm forgotten; `session` + 1 | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume)<br>ASSUMED: [an outage that drops the API socket](block-issues.md#an-outage-that-drops-the-api-socket) |
| Unknown | any | any | socket opened | `tws` Unknown since now; every farm forgotten | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| Up, Lost | any | any | socket opened | `tws` Unknown since now; every farm forgotten | LIBRARY: a connect or reconnect attempt failed in its handshake after TWS sent notices, and the next attempt opens a socket |
| any | market data, sec-def | not reported | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data, sec-def | not reported | farm broken | the farm takes the notice's status | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| any | market data | not reported | farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | not reported | farm connecting | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data, sec-def | OK | farm broken | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| any | market data | OK | farm inactive | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data | OK | farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data, sec-def | broken | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices)<br>[Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| any | market data | broken | farm inactive | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| any | market data | broken | farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | inactive | farm OK, farm broken, farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | connecting | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data | connecting | farm broken, farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | inactive | farm inactive | nothing changes | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data, sec-def | OK | farm OK | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data, sec-def | broken | farm broken | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | connecting | farm connecting | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | not reported | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | historical data | not reported | farm broken | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | OK | farm broken | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| any | historical data | not reported, OK | farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | OK | farm OK | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | broken | farm OK | the farm takes the notice's status | [Internet cut: restore notices and which streams resume](wire-facts/protocol.md#internet-cut-restore-notices-and-which-streams-resume) |
| any | historical data | broken | farm broken | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | broken | farm inactive | the farm takes the notice's status | ASSUMED: [a broken HMDS farm that goes inactive (2107) instead of OK](block-issues.md#a-broken-hmds-farm-that-goes-inactive-2107-instead-of-ok) |
| any | historical data | inactive | farm broken | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | inactive | farm OK | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | inactive | farm inactive | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |

## First connect while TWS restarts

[`ClientBuilder::connect_retry_for`](https://docs.rs/ibapi/latest/ibapi/client/struct.ClientBuilder.html#method.connect_retry_for)
(and the [blocking builder's](https://docs.rs/ibapi/latest/ibapi/client/blocking/struct.ClientBuilder.html#method.connect_retry_for))
retries the first connect while TWS turns it away as a restarting TWS did: a refused port, then a
reset handshake after notice 10141 ("Paper trading disclaimer must first be accepted for API
connection."), with no disclaimer dialog shown. A caller gets a connected client, or the error
that ended the retry. This is a policy rather than a machine: after each failed attempt,
`ConnectRetry::delay` in `src/connection/common.rs` gives the wait before the next attempt, or the
error to fail with. Waits follow the reconnect's backoff (1, 2, 3, 5 s ... up to 30 s), the last
cut so the last attempt starts as the budget ends; each attempt runs to its own limits, and both
clients return the same error.

Only a paper account sends 10141. Any failure of an attempt that delivered it is retried, whatever
the close looks like. After a weekend restart, a paper TWS waited at its disclaimer dialog and sent
10141 on every attempt for at least 19 minutes, so a `connect_retry_for(90 s)` client spent its
whole budget. When the budget ends after any attempt delivered a 10141, the error is that notice,
not the reset or end of file after it. A client cannot tell this form from the one that clears
within 15 s. A restart can also refuse the port and then connect with no 10141, and a
`connect_retry_for(90 s)` client started 10 s after the drop connected after 5.8 s ([A paper TWS
restart that refuses the port, then connects](wire-facts/protocol.md#a-paper-tws-restart-that-refuses-the-port-then-connects)).
A live account never sends 10141, so there only a refused port and a reset are
retried.

Unlike the machines above, this table does not cover every input: its rows are samples of the
policy (each kind of error, and the budget's edges), and a test runs each row through `delay`
(table in `common_tests.rs`). The retry loops are tested on a fake clock (blocking) and a paused
clock (async).

| Attempt failed with | Notice 10141 | Seconds since the first attempt (budget 10 s) | Then | Evidence |
| --- | --- | --- | --- | --- |
| port refused (also TWS not running, or its API disabled) | none | 0 | wait 1 s, try again | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)<br>[A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)<br>[A paper TWS restart that refuses the port, then connects](wire-facts/protocol.md#a-paper-tws-restart-that-refuses-the-port-then-connects)<br>ASSUMED: [connect to TWS with its API disabled, and from a host it does not trust, and record each error](block-issues.md#connect-to-tws-with-its-api-disabled-and-from-a-host-it-does-not-trust-and-record-each-error) |
| reset in the handshake | none | 0 | wait 1 s, try again | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)<br>ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| the reset met on a write | none | 0 | wait 1 s, try again | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| a broken socket (the async socket after a write the reset cut off) | none | 0 | wait 1 s, try again | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| reset in the handshake | this attempt | 0 | wait 1 s, try again | [A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart) |
| end of file | this attempt | 0 | wait 1 s, try again | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)<br>ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| handshake closed | this attempt | 0 | wait 1 s, try again | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect)<br>ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| handshake closed | none | 0 | fail with the error | ASSUMED: [connect to TWS with its API disabled, and from a host it does not trust, and record each error](block-issues.md#connect-to-tws-with-its-api-disabled-and-from-a-host-it-does-not-trust-and-record-each-error) |
| end of file after the handshake ack | none | 0 | fail with the error | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| connection aborted | none | 0 | fail with the error | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| client id in use (326) | none | 0 | fail with the error | [Duplicate client id (326)](wire-facts/protocol.md#duplicate-client-id-326) |
| client id in use (326) | an earlier attempt | 0 | fail with the error | [Duplicate client id (326)](wire-facts/protocol.md#duplicate-client-id-326)<br>LIBRARY: an error not retried is this attempt's, whatever came before |
| bad address | none | 0 | fail with the error | LIBRARY: waiting does not fix it |
| no startup reply in time | none | 0 | fail with the error | ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| port refused, wait ends at the budget | none | 9 | wait 1 s, try again | LIBRARY: the budget bounds when attempts start |
| port refused, last wait cut to the budget | none | 9.5 | wait 0.5 s, try again | [A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)<br>LIBRARY: the last attempt starts as the budget ends, and runs to its own limits |
| port refused, no budget left | none | 10 | fail with the error | LIBRARY: the budget is spent; the error is the last attempt's |
| end of file, no budget left | this attempt | 10 | fail with notice 10141 | LIBRARY: a reset or end of file after notice 10141 says less than the notice<br>ASSUMED: [start a client with connect_retry_for while TWS restarts, and record each attempt's error](block-issues.md#start-a-client-with-connect_retry_for-while-tws-restarts-and-record-each-attempts-error) |
| reset in the handshake, no budget left | this attempt | 10 | fail with notice 10141 | [A paper TWS waiting at its disclaimer after a restart](wire-facts/protocol.md#a-paper-tws-waiting-at-its-disclaimer-after-a-restart)<br>LIBRARY: a reset or end of file after notice 10141 says less than the notice |
| port refused, no budget left | an earlier attempt | 10 | fail with notice 10141 | LIBRARY: a reset or end of file after notice 10141 says less than the notice |
