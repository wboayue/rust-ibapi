# State machines

Interactive Brokers documents what each TWS message means, not the order TWS sends messages in,
so a client that recovers streams or tracks connectivity has to encode what TWS was seen to do.
Where this client's behavior depends on that order, the behavior is a table on this page. Each
row says what the client does on one event in one state, and cites a recording in
[`docs/wire-facts`](wire-facts/README.md) or the probe that would settle it. A test compares
every row with what the code does, and fails when they disagree or when this page does not hold
the table the test renders. A message no row expects logs a warning that starts with `spec gap:`.

To read a row: in these states, on this event, the next state and the action are the ones given.
`any` covers every value of its column, and `same` keeps the state.

Each item in an Evidence column is one of:

- a link to a heading in `docs/wire-facts`: behavior recorded on a live TWS or IB Gateway;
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

## Extending tables

A row claims only the combinations of state and event that its recording shows. Any other
combination is a gap, unsettled, or a row marked `ASSUMED:` with the probe that would settle it. A
row for a choice the library makes, which says nothing about TWS, is marked `LIBRARY:` with its
reason. Change a table from a recording, never from a guess.

**Add or change a row:**

1. Run the probe on a paper TWS or IB Gateway, as the
   [`live-probe` skill](../.claude/skills/live-probe/SKILL.md) says, with `IBAPI_RAW_CAPTURE_DIR` set.
2. Record the result under a `###` heading in a `docs/wire-facts/*.md` file, in its
   [entry format](wire-facts/README.md#entry-format), with what the run did not observe.
3. Edit the row in the machine's test file (`ROWS` in `resubscribe_tests.rs`), and the code if the
   behavior changes. Evidence is `"file.md#heading-anchor"`, `"ASSUMED: <probe heading>"` or
   `"LIBRARY: <reason>"`.
4. Run the machine's tests. They fail for a pair of state and event with no row or two rows, and for
   a cited heading or probe that does not exist.
5. Run `docs_mirror_the_table`. While this page differs from the table, it fails and prints the
   table to paste: replace the old table here with it and run the test again.

**Settle an `ASSUMED:` row.** Run the probe under its heading in
[`docs/block-issues.md`](block-issues.md#state-machines-open-assumptions), record the wire fact,
and point each row that cites the probe at the new heading. If the recording contradicts a row,
fix the row and the code. Then delete the probe's heading: the evidence check fails while a row
still cites it.

**Report a `spec gap:` line.** Open an issue with the line and the notices around it. The notices
become a recording (steps 1 and 2), and the recording becomes the row.

**Add a machine:**

1. Log a gap where no row expects an event: `warn_spec_gap("<machine>", &state, &event)`.
2. Write the table as data in the module's test file: rows with evidence, and the pairs no caller
   produces with a reason.
3. Test that every pair is one row or one gap, that the code does what the row says, and that
   `take_gaps()` holds a `spec gap: <machine>: ...` line exactly for the rows that log one.
4. Test the evidence with `spec_evidence::check`. A wire-facts file missing from
   `spec_evidence::wire_facts` needs a line there.
5. Render the table with `spec_evidence::cell` for Evidence, test it with
   `spec_evidence::assert_mirrored`, and add a `##` section here with the states and events in plain
   words and the rendered table.

## Cancel replies

[`Notice::cancel_reply()`](https://docs.rs/ibapi/latest/ibapi/struct.Notice.html#method.cancel_reply)
returns a [`CancelReply`](https://docs.rs/ibapi/latest/ibapi/enum.CancelReply.html) for a notice
that answers a cancel: what that one notice says about the order. The codes say less than they
seem. A 161 follows a cancel that ended the order as well as one that changed nothing, and a 10148
names the order's state only in its text. What became of the order can need the order's status
updates too: a Cancelled status ends it, a 161 alone is inconclusive, and a reply to one cancel can
reach another cancel's subscription. On IB Gateway, read the order lists before treating a 10147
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

## Resubscribing streams

[`Client::resubscribing`](https://docs.rs/ibapi/latest/ibapi/client/struct.Client.html#method.resubscribing)
(and the [blocking client's](https://docs.rs/ibapi/latest/ibapi/client/blocking/struct.Client.html#method.resubscribing))
keeps a stream going across a lost connection and a 10182 that ended a keep-up-to-date bar
request. The caller sees the stream's items, a marker where each gap is (`Gap::Reconnected` after
a reconnect, or the 10182 notice), then the items of the reopened request. The loop is one function, `step` in `src/subscriptions/resubscribe.rs`; the
blocking iterator and the async stream only carry out its actions and report what happened next.
The table lives in `resubscribe_tests.rs`, and a test runs every pair of state and event through
`step`: each pair is one row, or one of the pairs no driver produces.

**States:**

- `opening`: about to send the request, the first time or after cancelling the old one.
- `reopening after a reconnect`: the connection was lost; once it is back, the request is sent
  again and `Gap::Reconnected` goes before its first item.
- `reopening unconfirmed`: a farm wait ended before TWS confirmed the historical-data farms back,
  and the request is sent anyway.
- `reading`: the client is reading the subscription for the caller.
- `holding`: the caller has the last item, and the client holds the subscription until the next
  poll.
- `waiting (farm down)` and `waiting (no farm down)`: a 10182 ended the request, and the client
  waits for the historical-data farms. The wait starts from a mark: the link state when the 10182
  arrived, or when the read returned for a subscription that took none. It is `farm down` when a
  historical-data farm was down at the mark.
- `ended`.

A request is unconfirmed when it went out before TWS confirmed the historical-data farms back and
no bar has arrived on it: `reading unconfirmed` and `holding unconfirmed`. In the Next state
column, `(unconfirmed kept)` keeps it as it was.

**Events:** the caller polls; the request was sent, failed, or met a lost connection; the
subscription returned data, a notice, a gap, an error, a lost connection, a 10182, or its end; the farm
watch woke the read with a confirmation; the cancel was written; the farm wait ended; the
reconnect ended. A listed notice or error is one from TWS that the code table below lists, or a
routine warning or data advisory. An unlisted one is any other from TWS. A lag gap is the
`Gap::Lagged` an async subscription yields when its consumer fell behind; a library error is the
client's own, such as a shutdown.

**What reopens a stream:** a lost connection reopens every stream, and a 10182 reopens a
keep-up-to-date bar request. A 1102 reopens only a request sent before TWS confirmed the
historical-data farms back; other streams resumed on their own request ids across it
([streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage)).
The [farm wait](#farm-wait) tables say when the farms count as confirmed.

**Left to the drivers:** a confirmation is reported before an item already queued. Sorting what a
subscription returned into an event is `Read::new`.

| In states | On event | Next state | Action | Evidence |
| --- | --- | --- | --- | --- |
| opening, reopening after a reconnect, reopening unconfirmed | caller polls | same | send the request | LIBRARY: the caller asks for the next item |
| holding, holding unconfirmed | caller polls | reading (unconfirmed kept) | read; wake on a confirmation if unconfirmed | LIBRARY: the caller asks for the next item |
| waiting (farm down) | caller polls | same | wait for the farms, up to 15 min | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage)<br>LIBRARY: a bound on a wait no notice may end; a reopen sent before the farms return is reopened again at their OK |
| waiting (no farm down) | caller polls | same | wait for the farms, up to 30 s | ASSUMED: [a 10182 with no historical-data farm reported down](block-issues.md#a-10182-with-no-historical-data-farm-reported-down) |
| ended | caller polls | ended | end the stream | LIBRARY: the stream has ended |
| opening | request sent | reading | read | LIBRARY: a first open, or a reopen after a cancel |
| reopening unconfirmed | request sent | reading unconfirmed | read; wake on a confirmation | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| reopening after a reconnect | request sent | holding | yield `Gap::Reconnected` | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| opening, reopening after a reconnect, reopening unconfirmed | connection lost while sending | same | wait for the reconnect | LIBRARY: a request refused or cut off by a lost connection reached no live session |
| opening, reopening after a reconnect, reopening unconfirmed | send failed | ended | yield the error | LIBRARY: an error opening the request is the caller's |
| opening, reopening after a reconnect, reopening unconfirmed | reconnected | same | send the request | LIBRARY: the connection is back |
| opening, reopening after a reconnect, reopening unconfirmed | reconnect failed | ended | yield the error | LIBRARY: the reconnect gave up |
| opening | cancel written | same | send the request | LIBRARY: the cancel is written before the reopen's request |
| reading unconfirmed | woken by a confirmation | opening | cancel | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| reading | woken by a confirmation | reading | read; log a spec gap | LIBRARY: a confirmation the read did not watch for; the subscription comes back, so the read goes on |
| reading, reading unconfirmed | woken for nothing | reading (unconfirmed kept) | read; wake on a confirmation if unconfirmed | LIBRARY: a farm change that concerns no wake-up of this request |
| reading, reading unconfirmed | data | holding | yield the item | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| reading, reading unconfirmed | listed notice | holding (unconfirmed kept) | yield the item | LIBRARY: the code is in the stream code table below, with its evidence |
| reading, reading unconfirmed | unlisted notice | holding (unconfirmed kept) | yield the item; log a spec gap | LIBRARY: no wire fact describes the code, so it is passed on and reported |
| reading, reading unconfirmed | lag gap | holding (unconfirmed kept) | yield the item | LIBRARY: a gap the library itself reports (`Gap::Lagged`) |
| reading, reading unconfirmed | a snapshot's last item | ended | yield the item | LIBRARY: nothing follows a snapshot's last item |
| reading, reading unconfirmed | connection lost | reopening after a reconnect | wait for the reconnect | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| reading, reading unconfirmed | 10182 | waiting (marked at the 10182) | yield the 10182 | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| reading, reading unconfirmed | 10182 with no mark | waiting (marked at the read) | yield the 10182 | LIBRARY: a subscription routed no mark, so the wait starts at the read |
| reading, reading unconfirmed | listed error | ended | yield the error | LIBRARY: the code is in the stream code table below, with its evidence |
| reading, reading unconfirmed | unlisted error | ended | yield the error; log a spec gap | LIBRARY: no wire fact describes the code, so it ends the stream for the caller to see, and is reported |
| reading, reading unconfirmed | library error | ended | yield the error | LIBRARY: the library's own error (a shutdown, a parse failure) ends the stream |
| reading, reading unconfirmed | subscription ended | ended | end the stream | LIBRARY: the subscription ended |
| waiting (farm down), waiting (no farm down) | wait ends: confirmed | opening | send the request | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| waiting (farm down), waiting (no farm down) | wait ends: farm inactive | reopening unconfirmed | send the request | ASSUMED: [2107 on a historical-data farm that reported broken](block-issues.md#2107-on-a-historical-data-farm-that-reported-broken) |
| waiting (farm down), waiting (no farm down) | wait ends: timed out | reopening unconfirmed | send the request | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| waiting (farm down), waiting (no farm down) | wait ends: session ended | reopening after a reconnect | wait for the reconnect | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |

Every other pair of state and event is one no driver produces. It logs a spec gap, and the loop
goes on as if the caller polled, or ends while the driver holds the subscription.

<details>
<summary>The 26 groups of pairs no driver produces</summary>

| In states | On events | Why no driver produces it |
| --- | --- | --- |
| opening, reopening after a reconnect, reopening unconfirmed | data, a snapshot's last item, listed notice, unlisted notice, lag gap, connection lost, 10182, 10182 with no mark, listed error, unlisted error, library error, subscription ended | no subscription is open |
| opening, reopening after a reconnect, reopening unconfirmed | woken by a confirmation, woken for nothing | no subscription is open |
| opening, reopening after a reconnect, reopening unconfirmed | wait ends: confirmed, wait ends: farm inactive, wait ends: timed out, wait ends: session ended | no farm wait runs |
| reopening after a reconnect, reopening unconfirmed | cancel written | only a reopen after a confirmation cancels |
| holding, holding unconfirmed | request sent, connection lost while sending, send failed | the subscription is held between items; only a poll goes on |
| holding, holding unconfirmed | data, a snapshot's last item, listed notice, unlisted notice, lag gap, connection lost, 10182, 10182 with no mark, listed error, unlisted error, library error, subscription ended | the subscription is held between items; only a poll goes on |
| holding, holding unconfirmed | woken by a confirmation, woken for nothing | the subscription is held between items; only a poll goes on |
| holding, holding unconfirmed | cancel written | the subscription is held between items; only a poll goes on |
| holding, holding unconfirmed | wait ends: confirmed, wait ends: farm inactive, wait ends: timed out, wait ends: session ended | the subscription is held between items; only a poll goes on |
| holding, holding unconfirmed | reconnected, reconnect failed | the subscription is held between items; only a poll goes on |
| reading, reading unconfirmed | caller polls | the driver holds the subscription |
| reading, reading unconfirmed | request sent, connection lost while sending, send failed | the driver holds the subscription |
| reading, reading unconfirmed | cancel written | the driver holds the subscription |
| reading, reading unconfirmed | wait ends: confirmed, wait ends: farm inactive, wait ends: timed out, wait ends: session ended | the driver holds the subscription |
| reading, reading unconfirmed | reconnected, reconnect failed | the driver holds the subscription |
| waiting (farm down), waiting (no farm down) | request sent, connection lost while sending, send failed | no request is open |
| waiting (farm down), waiting (no farm down) | data, a snapshot's last item, listed notice, unlisted notice, lag gap, connection lost, 10182, 10182 with no mark, listed error, unlisted error, library error, subscription ended | no request is open |
| waiting (farm down), waiting (no farm down) | woken by a confirmation, woken for nothing | no request is open |
| waiting (farm down), waiting (no farm down) | cancel written | no request is open |
| waiting (farm down), waiting (no farm down) | reconnected, reconnect failed | no reconnect wait runs |
| ended | request sent, connection lost while sending, send failed | the stream has ended |
| ended | data, a snapshot's last item, listed notice, unlisted notice, lag gap, connection lost, 10182, 10182 with no mark, listed error, unlisted error, library error, subscription ended | the stream has ended |
| ended | woken by a confirmation, woken for nothing | the stream has ended |
| ended | cancel written | the stream has ended |
| ended | wait ends: confirmed, wait ends: farm inactive, wait ends: timed out, wait ends: session ended | the stream has ended |
| ended | reconnected, reconnect failed | the stream has ended |

</details>

**Stream codes:** a code from TWS in this table is passed on with no spec gap. An unlisted notice
is yielded and an unlisted error ends the stream, as before, and each also logs a spec gap with its
code and text.

| Code from TWS | Read as | Evidence |
| --- | --- | --- |
| 165 | notice: yielded | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| 2151 | notice: yielded | [A positions request during an internet outage gets 2151, then nothing](wire-facts/accounts.md#a-positions-request-during-an-internet-outage-gets-2151-then-nothing) |
| 10089 | notice: yielded | [10089 ends the request without an end marker](wire-facts/protocol.md#10089-ends-the-request-without-an-end-marker) |
| 10167 | notice: yielded | [10089 ends the request without an end marker](wire-facts/protocol.md#10089-ends-the-request-without-an-end-marker) |
| 10197 | notice: yielded | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| 10299 | notice: yielded | [10299 `whatToShow` substitution](wire-facts/market-data.md#10299-whattoshow-substitution) |
| 162 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| 200 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error)<br>[Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| 321 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| 354 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| 420 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| 2151 | error: ends the stream | [A positions request during an internet outage gets 2151, then nothing](wire-facts/accounts.md#a-positions-request-during-an-internet-outage-gets-2151-then-nothing) |
| 10092 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| 10168 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| 10189 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| 10314 | error: ends the stream | [Cancel after a request-bound terminal error](wire-facts/protocol.md#cancel-after-a-request-bound-terminal-error) |
| any warning or data advisory (`Notice::category()`) | notice: yielded | LIBRARY: the crate classifies the code as a warning or a data advisory, after which TWS goes on with the request |

## Farm wait

`Client::resubscribing` compares the link state when the stream's request went out (or a 10182
ended it) with now, and asks two questions, one table each: has TWS confirmed the historical-data
farms back; how does a farm wait end. The answers are `confirmed` and `recovery` in
`src/transport/farm_watch.rs`, and the tables live in `farm_watch_tests.rs`. A test runs all 108
reachable combinations through the two functions: every combination is exactly one row of each
table, and the answer is compared.

The columns: the historical-data farm at the mark (not down, broken, or inactive after broken);
whether one broke since; the farm now; whether a 1101 or 1102 came since; and whether the session
ended, by a lost connection or by the client closing. A farm is inactive after broken when it went
inactive (2107) after reporting broken, with no OK, 1101 or 1102 since; nothing says it serves
again, so it counts as down. A lost connection forgets every farm, so after one the farm is never
down.

A session that ended confirms nothing: its requests are gone, so the stream reopens behind
`Gap::Reconnected`, and nothing is cancelled.

| Historical farm at the mark | Broke since | Now | Restored since | Session ended | Confirmed | Evidence |
| --- | --- | --- | --- | --- | --- | --- |
| any | any | any | any | connection lost | no | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| any | any | any | any | client closed | no | LIBRARY: the client shut down; its requests are gone |
| any | any | any | 1102, 1101 | no | yes | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>ASSUMED: [a 1101 or 1102 while a historical-data farm still reports broken](block-issues.md#a-1101-or-1102-while-a-historical-data-farm-still-reports-broken) |
| broken, inactive after broken | any | not down | no | no | yes | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| not down | yes | not down | no | no | yes | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| not down | no | not down | no | no | no | ASSUMED: [a 10182 with no historical-data farm reported down](block-issues.md#a-10182-with-no-historical-data-farm-reported-down) |
| any | any | broken | no | no | no | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| any | any | inactive after broken | no | no | no | ASSUMED: [2107 on a historical-data farm that reported broken](block-issues.md#2107-on-a-historical-data-farm-that-reported-broken) |

| Historical farm at the mark | Broke since | Now | Restored since | Session ended | Farm wait ends | Evidence |
| --- | --- | --- | --- | --- | --- | --- |
| any | any | any | any | connection lost | session ended | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| any | any | any | any | client closed | session ended | LIBRARY: the client shut down |
| any | any | any | 1102, 1101 | no | confirmed | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>ASSUMED: [a 1101 or 1102 while a historical-data farm still reports broken](block-issues.md#a-1101-or-1102-while-a-historical-data-farm-still-reports-broken) |
| broken, inactive after broken | any | not down | no | no | confirmed | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| not down | yes | not down | no | no | confirmed | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| any | any | inactive after broken | no | no | farm inactive | ASSUMED: [2107 on a historical-data farm that reported broken](block-issues.md#2107-on-a-historical-data-farm-that-reported-broken) |
| any | any | broken | no | no | keeps waiting until its deadline | [Streams across an internet outage](wire-facts/market-data.md#streams-across-an-internet-outage) |
| not down | no | not down | no | no | keeps waiting until its deadline | ASSUMED: [a 10182 with no historical-data farm reported down](block-issues.md#a-10182-with-no-historical-data-farm-reported-down) |

## Link state

[`Client::link_state()`](https://docs.rs/ibapi/latest/ibapi/client/struct.Client.html#method.link_state)
returns a [`LinkState`](https://docs.rs/ibapi/latest/ibapi/struct.LinkState.html): TWS's link to
IB as a [`TwsLink`](https://docs.rs/ibapi/latest/ibapi/enum.TwsLink.html) (`Up`, `Lost { since }`
or `Unknown { since }`), the last status of each data farm this session, and three counters:
`epoch` (1101s and 1102s seen), `data_losses` (1101s seen) and `session` (connections lost). TWS
sends 1100 when its link to IB is lost (2110 to a session that connects during the outage), 1101
or 1102 when it is back, and a farm notice when a data farm breaks, recovers, connects or goes
idle. It sends nothing while the link is up, so a healthy
session stays `Unknown`. The client applies each notice before the notice stream delivers it, and
the farm wait above reads the same state.

The machine is `LinkMachine::step` in `src/transport/link_state.rs`, and its table lives in
`link_state_tests.rs`. A test runs all 3792 reachable inputs through `step`: every input is
exactly one row, and the whole state after the step is compared, including what the farm wait
reads.

The columns: `tws` before the event; the kind and last status of the farm a farm notice reports on;
whether the client was closed; the event: a notice, the client opening a socket to TWS before the
handshake (on the connect and on every reconnect), a lost connection, or the client closing. Which
statuses a farm kind can have comes from its notice codes. Whether the farm is named, and other
farms, are not columns: no row depends on them. Then gives what changes, in `LinkState` fields;
"historical breaks" counts the historical-data farms that reported broken, which the farm wait
reads.

A 1101 or 1102 while the link is up means the 1100 was missed or never sent. The machine logs a
spec gap and still applies the notice: the link is up, and a 1101 still counts as data lost.

A session that connects during an outage gets no 1100: TWS sends 2110 in its handshake, then the
same 1102 as the older sessions at the restore. `Unknown` and a 1100 still holds for a session's
own first outage, but a session that connects mid-outage leaves `Unknown` on the 2110. A 2110 on a
session whose link a notice already reported has not been seen: `Lost` keeps its first `since`,
and `Up` goes to `Lost` with a spec gap.

| Link | Farm kind | Farm before | Client closed | Event | Then | Evidence |
| --- | --- | --- | --- | --- | --- | --- |
| Up | any | any | any | 1100 (link lost) | `tws` Lost since now | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| Unknown | any | any | any | 1100 (link lost) | `tws` Lost since now | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>[A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage) |
| Lost | any | any | any | 1100 (link lost) | nothing changes | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| Lost | any | any | any | 1102 (restored, data kept) | `tws` Up; no farm inactive after broken; `epoch` + 1 | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| Unknown | any | any | any | 1102 (restored, data kept) | `tws` Up; no farm inactive after broken; `epoch` + 1 | [A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage) |
| Up | any | any | any | 1102 (restored, data kept) | no farm inactive after broken; `epoch` + 1; logs a spec gap | ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Lost | any | any | any | 1101 (restored, data lost) | `tws` Up; no farm inactive after broken; `epoch` + 1; `data_losses` + 1 | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101) |
| Unknown | any | any | any | 1101 (restored, data lost) | `tws` Up; no farm inactive after broken; `epoch` + 1; `data_losses` + 1 | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>[A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101) |
| Up | any | any | any | 1101 (restored, data lost) | no farm inactive after broken; `epoch` + 1; `data_losses` + 1; logs a spec gap | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>ASSUMED: [an outage that ends in 1101](block-issues.md#an-outage-that-ends-in-1101)<br>ASSUMED: [a 1101 or 1102 with no 1100 before it on the session](block-issues.md#a-1101-or-1102-with-no-1100-before-it-on-the-session) |
| Unknown | any | any | any | 2110 | `tws` Lost since now | [A session that connects during an internet outage](wire-facts/protocol.md#a-session-that-connects-during-an-internet-outage) |
| Lost | any | any | any | 2110 | nothing changes | ASSUMED: [a 2110 on a session whose link a notice already reported](block-issues.md#a-2110-on-a-session-whose-link-a-notice-already-reported) |
| Up | any | any | any | 2110 | `tws` Lost since now; logs a spec gap | ASSUMED: [a 2110 on a session whose link a notice already reported](block-issues.md#a-2110-on-a-session-whose-link-a-notice-already-reported) |
| any | any | any | any | 1300 | nothing changes | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>ASSUMED: [a 1300 during an outage or a TWS restart](block-issues.md#a-1300-during-an-outage-or-a-tws-restart) |
| any | any | any | any | any other notice | nothing changes | LIBRARY: the machine reads 1100, 1101, 1102, 2110 and the farm codes only |
| Up, Unknown | any | any | any | connection lost | `tws` Unknown since now; every farm forgotten; no farm inactive after broken; `session` + 1 | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| Lost | any | any | any | connection lost | `tws` Unknown since now; every farm forgotten; no farm inactive after broken; `session` + 1 | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing)<br>ASSUMED: [an outage that drops the API socket](block-issues.md#an-outage-that-drops-the-api-socket) |
| Unknown | any | any | any | socket opened | `tws` Unknown since now; every farm forgotten; no farm inactive after broken | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| Up, Lost | any | any | any | socket opened | `tws` Unknown since now; every farm forgotten; no farm inactive after broken | LIBRARY: a connect or reconnect attempt failed in its handshake after TWS sent notices, and the next attempt opens a socket |
| any | any | any | no | client closed | the client is closed | LIBRARY: the client shut down |
| any | any | any | yes | client closed | nothing changes | LIBRARY: the client shut down already |
| any | market data, sec-def | not reported | any | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data, sec-def | not reported | any | farm broken | the farm takes the notice's status | [TWS restart and reconnect](wire-facts/protocol.md#tws-restart-and-reconnect) |
| any | market data | not reported | any | farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | not reported | any | farm connecting | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data, sec-def | OK | any | farm broken | the farm takes the notice's status | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| any | market data | OK | any | farm inactive | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data | OK | any | farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data, sec-def | broken | any | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices)<br>[Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| any | market data | broken | any | farm inactive | the farm takes the notice's status | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| any | market data | broken | any | farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | inactive | any | farm OK, farm broken, farm connecting | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | connecting | any | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data | connecting | any | farm broken, farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | inactive | any | farm inactive | nothing changes | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | market data, sec-def | OK | any | farm OK | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data, sec-def | broken | any | farm broken | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | market data | connecting | any | farm connecting | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | not reported | any | farm OK | the farm takes the notice's status | [Data-farm notices](wire-facts/protocol.md#data-farm-notices) |
| any | historical data | not reported | any | farm broken | the farm takes the notice's status; historical breaks + 1 | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | OK | any | farm broken | the farm takes the notice's status; historical breaks + 1 | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| any | historical data | not reported, OK | any | farm inactive | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | OK | any | farm OK | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | broken | any | farm OK | the farm takes the notice's status | [Internet outage: notices and timing](wire-facts/protocol.md#internet-outage-notices-and-timing) |
| any | historical data | broken | any | farm broken | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | broken | any | farm inactive | the farm takes the notice's status; the farm is inactive after broken | ASSUMED: [2107 on a historical-data farm that reported broken](block-issues.md#2107-on-a-historical-data-farm-that-reported-broken) |
| any | historical data | inactive | any | farm broken | the farm takes the notice's status; historical breaks + 1 | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | inactive | any | farm OK | the farm takes the notice's status | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | inactive | any | farm inactive | nothing changes | ASSUMED: [record every data-farm notice through outages and TWS restarts](block-issues.md#record-every-data-farm-notice-through-outages-and-tws-restarts) |
| any | historical data | inactive after broken | any | farm broken | the farm takes the notice's status; no longer inactive after broken; historical breaks + 1 | ASSUMED: [2107 on a historical-data farm that reported broken](block-issues.md#2107-on-a-historical-data-farm-that-reported-broken) |
| any | historical data | inactive after broken | any | farm OK | the farm takes the notice's status; no longer inactive after broken | ASSUMED: [2107 on a historical-data farm that reported broken](block-issues.md#2107-on-a-historical-data-farm-that-reported-broken) |
| any | historical data | inactive after broken | any | farm inactive | nothing changes | ASSUMED: [2107 on a historical-data farm that reported broken](block-issues.md#2107-on-a-historical-data-farm-that-reported-broken) |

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
