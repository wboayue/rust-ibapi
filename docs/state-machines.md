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
