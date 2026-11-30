# State machines

Interactive Brokers documents what each TWS message means, not the order TWS sends messages in,
so a client that recovers streams or tracks connectivity has to encode what TWS was seen to do.
Where this client's behaviour depends on that order, the behaviour is a table on this page. Each
row says what the client does on one event in one state, and cites a recording in
[`docs/wire-facts`](wire-facts/README.md) or the probe that would settle it. A test compares
every row with what the code does, and fails when they disagree or when this page does not hold
the table the test renders. A message no row expects logs a warning that starts with `spec gap:`.

To read a row: in these states, on this event, the next state and the action are the ones given.
`any` covers every value of its column, and `same` keeps the state.

Each item in an Evidence column is one of:

- a link to a heading in `docs/wire-facts`: behaviour recorded on a live TWS or IB Gateway;
- `ASSUMED:` with a link to a probe in [`docs/block-issues.md`](block-issues.md#state-machines-open-assumptions):
  not yet recorded; the probe says what to run to settle it;
- `LIBRARY:` with a reason: an event the library itself produces, or a choice that makes no claim
  about TWS.

A gap is logged in one shape for every machine:

```text
spec gap: <machine>: state <state>, event <event>
```

It means the client met something the tables do not cover, most often a message from TWS that no
recording describes. Report it in an issue with the notices around it: it is the next recording,
and the next row.

## Cancel replies

[`Notice::cancel_reply()`](https://docs.rs/ibapi/latest/ibapi/struct.Notice.html#method.cancel_reply)
returns a [`CancelReply`](https://docs.rs/ibapi/latest/ibapi/enum.CancelReply.html) for a notice
that answers a cancel: what that one notice says about the order. The codes say less than they
seem. A 161 follows a cancel that ended the order as well as one that changed nothing, and a 10148
names the order's state only in its text. What became of the order can need the order's status
updates too: a Cancelled status ends it, a 161 alone is inconclusive, and a reply to one cancel can
reach another cancel's subscription. On IB Gateway, read the order lists before treating a 10147
as an order never created.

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
| 10363 | Non-ASCII symbol in field CancelOrderRequest.orderCancel.extOperator | no | `Refused` | [`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels) |
| 10363 | Non-ASCII symbol in field PlaceOrderRequest.order.extOperator | yes | none: not a cancel reply | [`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels) |
| 10242 | Fractional-sized order cannot be modified via API. | no | none: not a cancel reply | [Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working) |
| 10148 | OrderId 1 that needs to be cancelled cannot be cancelled, state: Filled. Order permId =1 | no | `InState { state: Some(Filled) }` | LIBRARY: the state is the word after "state:" |
| 10148 | OrderId 1 that needs to be cancelled cannot be cancelled, state: Frozen. | no | `InState { state: Some(Unknown("Frozen")) }` | LIBRARY: a state the crate does not know is kept as Unknown |
| 10148 | Order 1 cannot be cancelled. | no | `InState { state: None }` | LIBRARY: a text with no state |

## Order frames

[`orders::order_meaning`](https://docs.rs/ibapi/latest/ibapi/orders/fn.order_meaning.html) says
what a frame TWS sent about an order means, as an
[`OrderMeaning`](https://docs.rs/ibapi/latest/ibapi/orders/enum.OrderMeaning.html). A frame is a
notice, an `OrderStatus`, or a row of an open-orders or completed-orders reply. A frame's code or
status often does not settle the order: a 201 rejects a new order and also refuses a change to a
working one, a 161 follows a cancel that ended the order as well as one that changed nothing, and
an `Inactive` status is a rejection, a hold for a locate, or neither yet known. It reads the frame in an
[`OrderContext`](https://docs.rs/ibapi/latest/ibapi/orders/struct.OrderContext.html): the last
status TWS sent for the order, and the caller's own request that is still open.
[`OrderTracker`](https://docs.rs/ibapi/latest/ibapi/orders/struct.OrderTracker.html) keeps that
context for one order by the pending-request rules below; the caller tells it each request it sends
and passes it the order's frames. For a cancel code
the function calls [`Notice::cancel_reply`](#cancel-replies) and adds the meanings that need the
context.

This is a classifier, not a machine: it has no state, and the tables have no next state. A row
claims a definite meaning only for what a recording shows. It covers the product of its columns,
and the evidence says which combinations the recordings show. Every other combination of a listed
code or status is `Unsettled`: the caller reads the order lists, which costs one look-up, where a
wrong definite meaning treats a live order as dead or a dead one as live. A caller that already
holds a terminal meaning keeps it: an `Unsettled` frame after `Filled`, `Cancelled`, or `Rejected`
does not reopen the order, and neither does an `Inactive` status that follows a 201. A definite meaning for a combination no recording shows is its own row,
marked `ASSUMED` with a probe. A test runs every listed code and status, and a sample of other
codes, against every last status and every pending request, and fails when a combination meets no
row or more than one, or when the function returns another meaning than the row (tables in
`meaning_tests.rs`). An example of each row is tested, and tests walk sequences of frames for a
plain fill, a rejection, a warning before the first status, a refused new order, a cancel, a
discarded held order, a refused and an accepted modify, a modify replaced by a cancel, a
reconnecting caller, and an exercise. They keep the context with `OrderTracker`, and a table
test runs each rule below that opens or closes the pending slot; one of them, a 201 before the `Inactive` status, walks an order of arrival no recording
shows. A row that rests on no recording and cannot be forced, the 201 for a working order with
nothing pending and the 135, logs `spec gap: order frames` when it meets a frame, so a log shows
the next recording.

**Pending request**: `OrderTracker` keeps these rules. An order has one pending slot, and a request the caller sends replaces the open
one. A notice refuses a request when `order_meaning` answers it with `ModifyRefused` or
`CancelRefused`. A request is open from the moment the caller sends it.

- `Place` (a new order, or an exercise): until the first status for the order, or the first notice
  for it, arrives. A status that follows a notice finds nothing pending.
- `Modify`: until a notice refuses it, a `Cancelled`, `ApiCancelled` or `Inactive` status arrives,
  the first notice after a `Filled` status arrives, or the caller sends another request. An accepted
  modify draws no positive answer, and a status that echoes it proves nothing: TWS refused modifies
  with a 201 after echoing statuses
  ([Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working)),
  and after `Filled` ([Modifying an order](wire-facts/orders.md#modifying-an-order)). A caller can
  end `Modify` after a bounded wait of its choosing: a late refusal then reads `Unsettled`. The probe
  on the delay between a modify's echoed status and its refusal will size that wait. A status or row that a pending modify
  cannot change gets its meaning with `Modify` pending too, and each such row without a recording is
  marked `ASSUMED`.
- `Cancel`: until a `Filled`, `Cancelled` or `ApiCancelled` status arrives, a notice refuses it, or the
  caller sends another request. A 202 or a 161 that follows the terminal status finds nothing pending.

In the Last status column, working means `PendingSubmit`, `PreSubmitted`, or `Submitted`.

**Not an input**: TWS's link to IB. No recorded row changes with it. Three rows were recorded
with the link lost and read the same: a held order's discard, a 10147 for an order placed after
the 1100, and `ApiCancelled` for an order cancelled before creation
([Orders during an internet outage](wire-facts/orders.md#orders-during-an-internet-outage)).

**Silence**: TWS sends no frame for these orders, and the function reads no absence.

- A held order (`transmit` false) sends nothing and is in no order list. Its cancel draws
  `Cancelled`, a 202 with a discard, and a 161
  ([Held orders](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)).
  What a missing row means depends on when the caller read the lists, so the caller decides.
- An order a 1104 names was never created when it was placed before the 1100, and was rejected with
  200 or created at the restore when placed after it
  ([Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104)). Pass the 1104 only
  for an order it names: the notice carries the ids in its text and nowhere else.
- A 355 or a 10242 arrives under request id 0 and names no order. Pass it to an order only when the
  caller has exactly one request pending across all its orders and that request is a `Modify`;
  otherwise it cannot be attributed, and the caller reads the order lists. A modify can stay pending
  for hours after TWS accepted it, so a 355 for a newly placed order would otherwise read as a
  refusal of the old modify.

**Texts**: three rows read the English text of a notice (the 202 reason, the 10148 state, and the
`Warning:` line of a 399), and the 10363 row reads the name of the request. A text that nearly
matches, such as `state:PendingCancel` with no space, is a combination no recording shows, and is
`Unsettled`. The 202 row reads the discard as `Notice::cancel_reply` does, in any case. A 161 after
a `Cancelled` status gives `discarded: true`: every recorded 161 after a `Cancelled` status followed
a 202 that named a discard. The 10363 recording is from IB Gateway, and the 321 row rests on a
Gateway recording too. A TWS set to another language is not probed.

### Notices

| Row | Notice | Text | Last status | Pending | Meaning | Evidence |
| --- | --- | --- | --- | --- | --- | --- |
| 1104 before any status | 1104 | any | none | none, `Place` | `AwaitingCreation` | [Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104) |
| 1104 after ApiPending | 1104 | any | `ApiPending` | none | `AwaitingCreation` | [Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104) |
| 200 before creation | 200 | any | none | none, `Place` | `Rejected { created: false }` | [Modify and directed routing refusals](wire-facts/orders.md#modify-and-directed-routing-refusals)<br>[Orders during an internet outage](wire-facts/orders.md#orders-during-an-internet-outage)<br>[Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104) |
| refused at entry | 110, 10244, 10317 | any | none | `Place` | `Rejected { created: false }` | [Order rejections outside the 200-399 band](wire-facts/orders.md#order-rejections-outside-the-200-399-band) |
| duplicate id on a new order | 103 | any | none | `Place` | `Rejected { created: false }` | [Order rejections outside the 200-399 band](wire-facts/orders.md#order-rejections-outside-the-200-399-band) |
| duplicate id on a change | 103 | any | none | `Modify` | `ModifyRefused { finished: false }` | [Modifying an order](wire-facts/orders.md#modifying-an-order) |
| discarded at entry | 461, 10311 | any | none | `Place` | `Rejected { created: true }` | [Orders TWS discards (461 and 10311)](wire-facts/orders.md#orders-tws-discards-461-and-10311) |
| 201 after Inactive | 201 | any | `Inactive` | none | `Rejected { created: true }` | [Order rejected with 201: events and listings](wire-facts/orders.md#order-rejected-with-201-events-and-listings)<br>[OCA groups](wire-facts/orders.md#oca-groups) |
| 201 or 321 on a change to a working order | 201, 321 | any | working | `Modify` | `ModifyRefused { finished: false }` | [Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working) |
| 201 after Filled | 201 | any | `Filled` | `Modify` | `ModifyRefused { finished: true }` | [Modifying an order](wire-facts/orders.md#modifying-an-order) |
| 201 on a working order with nothing pending | 201 | any | working | none | `Unsettled` | ASSUMED: [A 201 for a working order with no request of the caller pending](block-issues.md#a-201-for-a-working-order-with-no-request-of-the-caller-pending) |
| 201 before any status | 201 | any | none | `Place` | `Rejected { created: true }` | ASSUMED: [A 201 that arrives before any status for the order](block-issues.md#a-201-that-arrives-before-any-status-for-the-order) |
| 321 on a new order (IB Gateway) | 321 | any | none | `Place` | `Rejected { created: false }` | [`adjusted_order_type` and `delta_neutral_order_type` echo](wire-facts/orders.md#adjusted_order_type-and-delta_neutral_order_type-echo) |
| 104 on a change | 104 | any | `Filled`, `Cancelled`, `Inactive` | `Modify` | `ModifyRefused { finished: true }` | [Modifying an order](wire-facts/orders.md#modifying-an-order)<br>[Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working) |
| change refused, order working | 105, 329, 434, 10067, 10241 | any | working | `Modify` | `ModifyRefused { finished: false }` | [Modifying an order](wire-facts/orders.md#modifying-an-order)<br>[Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working) |
| change refused under request id 0 | 355, 10242 | any | working | `Modify` | `ModifyRefused { finished: false }` | [Modifying an order](wire-facts/orders.md#modifying-an-order)<br>[Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working) |
| 202 with a discard | 202 | the reason contains `discarded`, in any case | `Cancelled` | none | `Cancelled { discarded: true }` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)<br>[Orders TWS discards (461 and 10311)](wire-facts/orders.md#orders-tws-discards-461-and-10311) |
| 202 with an empty reason | 202 | the reason is empty | `Cancelled` | none | `Cancelled { discarded: false }` | [Cancel replies, and a cancel that races a fill](wire-facts/orders.md#cancel-replies-and-a-cancel-that-races-a-fill)<br>[161 after a discard, and a cancel while one is in flight](wire-facts/orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight) |
| 10147 for an order TWS never created | 10147 | any | none, `ApiPending` | `Cancel` | `CancelRefused(NotFound)` | [Cancel refusals](wire-facts/orders.md#cancel-refusals)<br>[Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104)<br>[Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release) |
| 10147 after a status | 10147 | any | working, `PendingCancel`, `Filled`, `Cancelled`, `Inactive`, `ApiCancelled` or unknown | `Cancel` | `CancelRefused(NotFound)` | [Non-US orders outside and during the trading session](wire-facts/orders.md#non-us-orders-outside-and-during-the-trading-session)<br>ASSUMED: [Cancel from a new connection an order filled on an earlier one (TWS and Gateway), and on Gateway one cancelled on an earlier one](block-issues.md#cancel-from-a-new-connection-an-order-filled-on-an-earlier-one-tws-and-gateway-and-on-gateway-one-cancelled-on-an-earlier-one) |
| 10148 for a cancel in flight | 10148 | the state is `PendingCancel` | working, `PendingCancel` | `Cancel` | `CancelInFlight` | [161 after a discard, and a cancel while one is in flight](wire-facts/orders.md#161-after-a-discard-and-a-cancel-while-one-is-in-flight) |
| 10148 for a filled order | 10148 | the state is `Filled` | `Filled` | `Cancel` | `CancelRefused(InState { state: Some(Filled) })` | [Cancel refusals](wire-facts/orders.md#cancel-refusals) |
| 10148 for a cancelled order | 10148 | the state is `Cancelled` | none, `Cancelled` | `Cancel` | `CancelRefused(InState { state: Some(Cancelled) })` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)<br>[Cancel from a new connection of an order finished on an earlier one](wire-facts/orders.md#cancel-from-a-new-connection-of-an-order-finished-on-an-earlier-one) |
| 10148 with an unknown or missing state | 10148 | the text names no state, or one that is not an order status | any | `Cancel` | `CancelRefused(InState { state })`, the state the text names | LIBRARY: a state the crate does not know is kept as Unknown, and a text with no state names none |
| 161 after Cancelled | 161 | any | `Cancelled` | none | `Cancelled { discarded: true }` | [Held orders: listings, cancel sequence, other clients, release](wire-facts/orders.md#held-orders-listings-cancel-sequence-other-clients-release)<br>[Orders TWS discards (461 and 10311)](wire-facts/orders.md#orders-tws-discards-461-and-10311) |
| 10363 about a cancel (IB Gateway, text paraphrased) | 10363 | the text names `CancelOrderRequest` | working | `Cancel` | `CancelRefused(Refused)` | [`ext_operator` and `manual_order_indicator` on orders and cancels](wire-facts/orders.md#ext_operator-and-manual_order_indicator-on-orders-and-cancels) |
| 399 with a Warning line | 399 | a line starts with `Warning:` | none | `Place` | `Advisory` | [Non-US orders outside and during the trading session](wire-facts/orders.md#non-us-orders-outside-and-during-the-trading-session) |
| 399 otherwise | 399 | no line starts with `Warning:` | any | any | `Unsettled` | [Cash quantity](wire-facts/orders.md#cash-quantity) |
| 10349 on an exercise_options request | 10349 | any | none | `Place` | `Advisory` | [`exercise_options` replies](wire-facts/orders.md#exercise_options-replies) |
| 2109 | 2109 | any | any | any | `Advisory` | ASSUMED: [A 2109 for an order that outside_rth does not suit](block-issues.md#a-2109-for-an-order-that-outside_rth-does-not-suit) |
| 404 | 404 | any | none, `ApiPending`, working | any | `Working { hold: Some(Locate) }` | ASSUMED: [A 404 and a locate hold on the short sale of a hard-to-borrow stock](block-issues.md#a-404-and-a-locate-hold-on-the-short-sale-of-a-hard-to-borrow-stock) |
| 135 | 135 | any | any | any | `Unsettled` | ASSUMED: [A 135 for an order id TWS does not know](block-issues.md#a-135-for-an-order-id-tws-does-not-know) |
| a listed code in another context | a code of a row above | any | any | any | `Unsettled` | LIBRARY: no recording shows this combination, so it settles nothing; read the order lists |
| another code of the order or error categories | another code, category OrderRejection, OrderChangeRejection, Error | any | any | any | `Unsettled` | LIBRARY: a code no row lists proves nothing about an order |
| another code of no order category | another code, category Cancellation, Warning, SystemMessage, RequestError, DataAdvisory | any | any | any | none: not about an order | LIBRARY: connectivity, data farm, request and data advisory notices concern no order |

### Statuses

An `OrderStatus` frame carries the status, `why_held`, and `filled`. Recorded `why_held` values are
the empty text (every status on a recorded order that works, a cancelled order, and a short sale off
hours), `trigger` (a simulated trailing order, `PreSubmitted`), and `child` (a bracket child,
`PreSubmitted`); `locate` is IB's documented value and was never recorded. A `why_held` must match
a recorded value whole: `Trigger`, `trigger,locate`, or any other text is `Unsettled`. Nothing
recorded shows a status with `filled` above 0 except the rows that list it. An `Inactive` status
alone is `Inactive`: a recorded rejection is a 201 that accompanies it (4 to 19 ms apart), the
notice rows turn the 201 into a rejection, and a locate hold, which was never recorded, may carry an
empty `why_held`. A cancel the caller did not send is recorded: an OCA group cancels its members,
and TWS cancels the rest of an order sized in cash.

| Row | Status | `why_held` | Filled | Last status | Pending | Meaning | Evidence |
| --- | --- | --- | --- | --- | --- | --- | --- |
| ApiPending | `ApiPending` | empty | nothing | none | `Place` | `AwaitingCreation` | [Orders during an internet outage](wire-facts/orders.md#orders-during-an-internet-outage)<br>[Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104) |
| PendingSubmit, first status | `PendingSubmit` | empty | nothing | none | `Place` | `Working { hold: Some(Unacknowledged) }` | [Option orders acknowledged late](wire-facts/orders.md#option-orders-acknowledged-late) |
| PendingSubmit after a change | `PendingSubmit` | empty | any | working | `Modify` | `Working { hold: Some(Unacknowledged) }` | [Modifying an order](wire-facts/orders.md#modifying-an-order) |
| PreSubmitted or Submitted, first status | `PreSubmitted`, `Submitted` | empty | any | none | none, `Place` | `Working { hold: None }` | [Cancel replies, and a cancel that races a fill](wire-facts/orders.md#cancel-replies-and-a-cancel-that-races-a-fill)<br>[Non-US orders outside and during the trading session](wire-facts/orders.md#non-us-orders-outside-and-during-the-trading-session)<br>[`why_held` values](wire-facts/orders.md#why_held-values)<br>[Cash quantity](wire-facts/orders.md#cash-quantity) |
| PreSubmitted or Submitted after a status | `PreSubmitted`, `Submitted` | empty | any | working | none, `Modify` | `Working { hold: None }` | [Non-US orders outside and during the trading session](wire-facts/orders.md#non-us-orders-outside-and-during-the-trading-session)<br>[Modifying an order](wire-facts/orders.md#modifying-an-order)<br>[Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working)<br>[Cash quantity](wire-facts/orders.md#cash-quantity) |
| PreSubmitted or Submitted after ApiPending | `PreSubmitted`, `Submitted` | empty | nothing | `ApiPending` | none | `Working { hold: None }` | [Orders TWS names in 1104](wire-facts/orders.md#orders-tws-names-in-1104)<br>ASSUMED: [A status after ApiPending for an order created at the restore of an outage](block-issues.md#a-status-after-apipending-for-an-order-created-at-the-restore-of-an-outage) |
| PreSubmitted, trigger, first status | `PreSubmitted` | `trigger` | nothing | none | none, `Place` | `Working { hold: Some(Trigger) }` | [`why_held` values](wire-facts/orders.md#why_held-values) |
| PreSubmitted, trigger, after a status | `PreSubmitted` | `trigger` | nothing | working | none | `Working { hold: Some(Trigger) }` | [`why_held` values](wire-facts/orders.md#why_held-values) |
| PreSubmitted, trigger, change pending | `PreSubmitted` | `trigger` | nothing | working | `Modify` | `Working { hold: Some(Trigger) }` | ASSUMED: [Statuses and listed rows of an order with an accepted modify](block-issues.md#statuses-and-listed-rows-of-an-order-with-an-accepted-modify) |
| PreSubmitted, child | `PreSubmitted` | `child` | nothing | none | `Place` | `Working { hold: Some(Child) }` | [Bracket child quantity follows the parent](wire-facts/orders.md#bracket-child-quantity-follows-the-parent) |
| PendingCancel after a status | `PendingCancel` | empty | any | working | none, `Cancel` | `CancelInFlight` | [Cancel replies, and a cancel that races a fill](wire-facts/orders.md#cancel-replies-and-a-cancel-that-races-a-fill)<br>[Option orders acknowledged late](wire-facts/orders.md#option-orders-acknowledged-late)<br>[Cash quantity](wire-facts/orders.md#cash-quantity)<br>[OCA groups](wire-facts/orders.md#oca-groups) |
| PendingCancel after a status, change pending | `PendingCancel` | empty | any | working | `Modify` | `CancelInFlight` | ASSUMED: [Statuses and listed rows of an order with an accepted modify](block-issues.md#statuses-and-listed-rows-of-an-order-with-an-accepted-modify) |
| PendingCancel, first status | `PendingCancel` | empty | any | none | `Cancel` | `CancelInFlight` | [Cancel replies, and a cancel that races a fill](wire-facts/orders.md#cancel-replies-and-a-cancel-that-races-a-fill) |
| Filled from working | `Filled` | empty | something | working | none, `Modify` | `Filled` | [Modifying an order](wire-facts/orders.md#modifying-an-order)<br>[`exercise_options` replies](wire-facts/orders.md#exercise_options-replies)<br>[Commission report timing and values](wire-facts/orders.md#commission-report-timing-and-values)<br>[Completed order `totalQuantity` is the unfilled quantity](wire-facts/orders.md#completed-order-totalquantity-is-the-unfilled-quantity)<br>[Cash quantity](wire-facts/orders.md#cash-quantity) |
| Filled from PendingCancel | `Filled` | empty | something | `PendingCancel` | none, `Cancel` | `Filled` | [Cancel replies, and a cancel that races a fill](wire-facts/orders.md#cancel-replies-and-a-cancel-that-races-a-fill)<br>[Cash quantity](wire-facts/orders.md#cash-quantity) |
| Filled from PendingCancel, change pending | `Filled` | empty | something | `PendingCancel` | `Modify` | `Filled` | ASSUMED: [Statuses and listed rows of an order with an accepted modify](block-issues.md#statuses-and-listed-rows-of-an-order-with-an-accepted-modify) |
| Cancelled from working | `Cancelled` | empty | any | working | `Cancel` | `Cancelled { discarded: false }` | [Cancel replies, and a cancel that races a fill](wire-facts/orders.md#cancel-replies-and-a-cancel-that-races-a-fill)<br>[Modifying an order](wire-facts/orders.md#modifying-an-order) |
| Cancelled from PendingCancel | `Cancelled` | empty | any | `PendingCancel` | none, `Cancel` | `Cancelled { discarded: false }` | [Option orders acknowledged late](wire-facts/orders.md#option-orders-acknowledged-late)<br>[OCA groups](wire-facts/orders.md#oca-groups) |
| Cancelled from PendingCancel, change pending | `Cancelled` | empty | any | `PendingCancel` | `Modify` | `Cancelled { discarded: false }` | ASSUMED: [Statuses and listed rows of an order with an accepted modify](block-issues.md#statuses-and-listed-rows-of-an-order-with-an-accepted-modify) |
| ApiCancelled | `ApiCancelled` | empty | nothing | none, `ApiPending` | `Cancel` | `Cancelled { discarded: false }` | [Orders during an internet outage](wire-facts/orders.md#orders-during-an-internet-outage)<br>[Modifying an order](wire-facts/orders.md#modifying-an-order) |
| Inactive, first status | `Inactive` | empty | nothing | none | none, `Place` | `Inactive` | [Order rejected with 201: events and listings](wire-facts/orders.md#order-rejected-with-201-events-and-listings)<br>[OCA groups](wire-facts/orders.md#oca-groups)<br>[`exercise_options` replies](wire-facts/orders.md#exercise_options-replies) |
| Inactive after a status | `Inactive` | empty | nothing | working | none | `Inactive` | [Order rejected with 201: events and listings](wire-facts/orders.md#order-rejected-with-201-events-and-listings) |
| Inactive, locate | `Inactive` | `locate` | nothing | none, `ApiPending`, working | any | `Working { hold: Some(Locate) }` | ASSUMED: [A 404 and a locate hold on the short sale of a hard-to-borrow stock](block-issues.md#a-404-and-a-locate-hold-on-the-short-sale-of-a-hard-to-borrow-stock) |
| Inactive after a refused modify | `Inactive` | empty | any | working | `Modify` | `Unsettled` | ASSUMED: [An Inactive status after a refused modify of a working order](block-issues.md#an-inactive-status-after-a-refused-modify-of-a-working-order) |
| a status the crate does not model | `Unknown` | any | any | any | any | `Unmodeled` | LIBRARY: a status string this version of the crate does not model |
| another combination | any | any | any | any | any | `Unsettled` | LIBRARY: no recording shows this combination, so it settles nothing; read the order lists |

### Listed rows

A row of an open-orders or completed-orders reply carries the status, the quantity filled, and, on a
completed row, `completed_status` text. It carries no `why_held`.

- **Open rows**: TWS follows each open row with the order's `OrderStatus`, in the same reply and when it
  lists the open orders at connect ([Overlapping open-order requests](wire-facts/orders.md#overlapping-open-order-requests),
  [`auto_open_orders` draws no reply](wire-facts/orders.md#auto_open_orders-draws-no-reply): a
  `reqAllOpenOrders` reply drew an order, its status and an end marker, and at connect TWS sent the
  resting order, its status and an `OpenOrderEnd`), and the status carries the `why_held`. Pass that status to `order_meaning` too. A caller that reconnects
  has no last status, and the status that follows the row meets the first-status rows of the status
  table. An open row alone, with no status known, says the order is listed and not whether it is
  held, so it is `Unsettled`. In the Its `why_held` column, the `why_held` of the last status.
- **Completed rows**: a completed row is final, so the rows ignore the last status and the pending
  request, and a completed row no row reads is `Finished`, never `Unsettled`. A completed row cancelled
  by the trader or by the system, or rejected by the system, is read from its `completed_status`. The
  rejection text is recorded on this project's paper TWS for every order a 201 rejected, 21 of them
  in a crypto run ([Crypto orders on PAXOS](wire-facts/orders.md#crypto-orders-on-paxos-time-in-force-and-cash-quantity)).
- **Open `Inactive` row**: the 201 recording lists the order in one poll that the recording says may
  have shown frames pushed to the client rather than rows of a reply.

| Row | Listing | Status | `completed_status` | Filled | Last status | Its `why_held` | Pending | Meaning | Evidence |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| open: PendingSubmit | open | `PendingSubmit` | n/a | nothing | none | empty, or no last status | `Place` | `Working { hold: Some(Unacknowledged) }` | [Option orders acknowledged late](wire-facts/orders.md#option-orders-acknowledged-late) |
| open: working, not held | open | `PreSubmitted`, `Submitted` | n/a | nothing | working | empty | none | `Working { hold: None }` | [`open_orders` excludes finished orders](wire-facts/orders.md#open_orders-excludes-finished-orders) |
| open: working, not held, change pending | open | `PreSubmitted`, `Submitted` | n/a | nothing | working | empty | `Modify` | `Working { hold: None }` | ASSUMED: [Statuses and listed rows of an order with an accepted modify](block-issues.md#statuses-and-listed-rows-of-an-order-with-an-accepted-modify) |
| open: PreSubmitted, trigger | open | `PreSubmitted` | n/a | nothing | working | `trigger` | none | `Working { hold: Some(Trigger) }` | [Refused modifies leave the order working](wire-facts/orders.md#refused-modifies-leave-the-order-working)<br>[`why_held` values](wire-facts/orders.md#why_held-values) |
| open: PreSubmitted, trigger, change pending | open | `PreSubmitted` | n/a | nothing | working | `trigger` | `Modify` | `Working { hold: Some(Trigger) }` | ASSUMED: [Statuses and listed rows of an order with an accepted modify](block-issues.md#statuses-and-listed-rows-of-an-order-with-an-accepted-modify) |
| open: PendingCancel | open | `PendingCancel` | n/a | nothing | none, working | empty, or no last status | `Cancel` | `CancelInFlight` | [Weekend cancel of a PreSubmitted ES order wedges in PendingCancel](wire-facts/orders.md#weekend-cancel-of-a-presubmitted-es-order-wedges-in-pendingcancel)<br>[Non-US orders outside and during the trading session](wire-facts/orders.md#non-us-orders-outside-and-during-the-trading-session) |
| open: PendingCancel, change pending | open | `PendingCancel` | n/a | nothing | none, working | empty, or no last status | `Modify` | `CancelInFlight` | ASSUMED: [Statuses and listed rows of an order with an accepted modify](block-issues.md#statuses-and-listed-rows-of-an-order-with-an-accepted-modify) |
| open: Inactive (the recording may show pushed frames) | open | `Inactive` | n/a | nothing | `Inactive` | empty | none | `Inactive` | [Order rejected with 201: events and listings](wire-facts/orders.md#order-rejected-with-201-events-and-listings) |
| open: Inactive, locate | open | `Inactive` | n/a | nothing | `Inactive` | `locate` | any | `Working { hold: Some(Locate) }` | ASSUMED: [A 404 and a locate hold on the short sale of a hard-to-borrow stock](block-issues.md#a-404-and-a-locate-hold-on-the-short-sale-of-a-hard-to-borrow-stock) |
| completed: Filled | completed | `Filled` | any | something | any | any | any | `Filled` | [Completed order `totalQuantity` is the unfilled quantity](wire-facts/orders.md#completed-order-totalquantity-is-the-unfilled-quantity) |
| completed: cancelled by the trader or the system | completed | `Cancelled` | `Cancelled by Trader`, starts `Cancelled by System:` | any | any | any | any | `Cancelled { discarded: false }` | [Completed order ids can be `0`](wire-facts/orders.md#completed-order-ids-can-be-0)<br>[`adjusted_order_type` and `delta_neutral_order_type` echo](wire-facts/orders.md#adjusted_order_type-and-delta_neutral_order_type-echo) |
| completed: rejected by the system | completed | `Cancelled` | starts `Rejected by System:` | nothing | any | any | any | `Rejected { created: true }` | [Crypto orders on PAXOS: time in force and cash quantity](wire-facts/orders.md#crypto-orders-on-paxos-time-in-force-and-cash-quantity)<br>[Order rejected with 201: events and listings](wire-facts/orders.md#order-rejected-with-201-events-and-listings) |
| completed: another row | completed | any | any | any | any | any | any | `Finished` | LIBRARY: a completed row is final; no row of the table reads how this one ended |
| open: a status the crate does not model | open | `Unknown` | n/a | any | any | any | any | `Unmodeled` | LIBRARY: a status string this version of the crate does not model |
| another open row | open | any | n/a | any | any | any | any | `Unsettled` | LIBRARY: no recording shows this combination, so it settles nothing; read the order lists |
