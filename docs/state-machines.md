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

## Fill matcher

[`FillMatcher`](https://docs.rs/ibapi/latest/ibapi/orders/struct.FillMatcher.html) joins each
execution to its commission report. TWS sends the two as separate messages that share only the
execution id, and a reply to `executions` lists a fill's execution again with its report inside
the reply. The matcher is a set of methods on a struct, not one step function, so its tables
live in `src/orders/fills_table_tests.rs`. Tests run every row through the real matcher.

**Coverage**: the first table covers one execution and its report, every state and every event.
The second covers a combo of the recorded shape (a combo-level execution and two legs of ratio 1,
each with a report) as sequences of arrivals: the recorded order, the other orders and the expiry
points the matcher handles differently, replies, and a revised leg. It does not cover:

- every combination of combo parts, combos of more than two legs, a leg filled by several
  executions, fills of one order interleaved, or a custom `expects_report` rule;
- an expiry that counts from a combo's first part while its other parts are younger: in the
  table every arrival of a sequence happens at one instant;
- a leg or a report that arrives after the expiry handed out its combo, other than the rows
  shown;
- the bounded memory of combos: an evicted announcement, or `memory(0)`, which turns
  announcements off;
- a reply that arrives before the live copies of a combo.

### One execution and its report

The table describes what the matcher does with one execution id, `e1`, when nothing is announced
as a combo. The test applies each event to a matcher in each state and compares the next state
of `e1` and the call's result, as text, with the row. Every pair of state and event is exactly one
row.

**States of `e1`**:

- `unknown`: the matcher holds nothing for `e1`, or its memory dropped it.
- `execution waiting`: the execution is held for its report.
- `report waiting`: the report is held for its execution.
- `handed out, no report`: the matcher returned the execution without a report, from
  `take_expired` or because its rule expects none. It remembers the id, so the first report is
  `Late`.
- `handed out, reported`: the matcher returned the fill with its report. A later report is a
  `Duplicate`.

**Events**: an execution; an execution whose rule expects no report; a report; the expiry
(`take_expired` after `max_wait`); a call before the expiry; `put_back`; a reply
(`pair_executions`) that lists the execution, the report, or both; and eviction, when newer
hand-outs push `e1` out of the bounded memory
([`DEFAULT_MEMORY`](https://docs.rs/ibapi/latest/ibapi/orders/struct.FillMatcher.html#associatedconstant.DEFAULT_MEMORY)
by default).

**Result column**: what the call returns, or the `Unpaired` bucket or reply fill where `e1`
lands. `+fee` marks a fill that carries its own commission report.

| Rule | State | Event | Next state | Result | Example | Evidence |
| --- | --- | --- | --- | --- | --- | --- |
| execution first | unknown | execution | execution waiting | nothing | then execution of `e1` | [Commission report timing and values](wire-facts/orders.md#commission-report-timing-and-values) |
| no report expected | unknown | execution, no report expected | handed out, no report | fill e1 | then execution, no report expected of `e1` | [`exercise_options` replies](wire-facts/orders.md#exercise_options-replies) |
| execution after its report | report waiting | execution<br>execution, no report expected | handed out, reported | fill e1 +fee | report of `e1`; then execution of `e1` | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the matcher pairs a report that arrives before its execution |
| execution repeated | execution waiting<br>handed out, no report<br>handed out, reported | execution<br>execution, no report expected | same | nothing | execution of `e1`; then execution of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>LIBRARY: a repeat of a held or handed-out execution is dropped<br>LIBRARY: the matcher remembers a bounded number of handed-out ids |
| report first | unknown | report | report waiting | Waiting | then report of `e1` | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the matcher pairs a report that arrives before its execution |
| report pairs | execution waiting | report | handed out, reported | Paired: e1 +fee | execution of `e1`; then report of `e1` | [Commission report timing and values](wire-facts/orders.md#commission-report-timing-and-values) |
| report repeated while waiting | report waiting | report | same | Duplicate | report of `e1`; then report of `e1` | LIBRARY: a second report for an execution is a duplicate |
| report after the hand-out | handed out, no report | report | handed out, reported | Late | execution of `e1`; expiry; then report of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills) |
| report repeated after the hand-out | handed out, reported | report | same | Duplicate | execution of `e1`; report of `e1`; then report of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>LIBRARY: a second report for an execution is a duplicate |
| before the expiry | unknown<br>execution waiting<br>report waiting<br>handed out, no report<br>handed out, reported | before expiry | same | nothing | execution of `e1`; then before expiry of `e1` | LIBRARY: the expiry takes what has waited at least max_wait |
| expiry, nothing held | unknown<br>handed out, no report<br>handed out, reported | expiry | same | nothing | then expiry of `e1` | LIBRARY: the expiry takes what has waited at least max_wait |
| waiting execution expires | execution waiting | expiry | handed out, no report | unpaired executions: e1 | execution of `e1`; then expiry of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| waiting report expires | report waiting | expiry | unknown | unpaired reports: e1 | report of `e1`; then expiry of `e1` | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| put back | handed out, no report | put back | execution waiting | taken back | execution of `e1`; expiry; then put back of `e1` | LIBRARY: put_back takes back only an execution handed out without a report |
| put back refused | unknown<br>execution waiting<br>report waiting<br>handed out, reported | put back | same | given back | execution of `e1`; then put back of `e1` | LIBRARY: put_back takes back only an execution handed out without a report |
| reply lists an unseen execution | unknown | reply lists the execution | handed out, no report | unpaired executions: e1 | then reply lists the execution of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills) |
| reply lists the execution of a waiting report | report waiting | reply lists the execution | handed out, reported | fills: e1 +fee | report of `e1`; then reply lists the execution of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>LIBRARY: the matcher pairs a report that arrives before its execution |
| reply repeats an execution | execution waiting<br>handed out, no report<br>handed out, reported | reply lists the execution | same | nothing | execution of `e1`; then reply lists the execution of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>LIBRARY: a repeat of a held or handed-out execution is dropped |
| reply lists a report with no execution | unknown | reply lists the report | same | unpaired reports: e1 | then reply lists the report of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills) |
| reply lists the report of a waiting execution | execution waiting | reply lists the report | handed out, reported | fills: e1 +fee | execution of `e1`; then reply lists the report of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>[Commission report timing and values](wire-facts/orders.md#commission-report-timing-and-values) |
| reply repeats a waiting report | report waiting | reply lists the report | same | nothing | report of `e1`; then reply lists the report of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>LIBRARY: a second report for an execution is a duplicate |
| reply lists the report after the hand-out | handed out, no report | reply lists the report<br>reply lists both | handed out, reported | unpaired reports: e1 | execution of `e1`; expiry; then reply lists the report of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills) |
| reply repeats a report | handed out, reported | reply lists the report<br>reply lists both | same | nothing | execution of `e1`; report of `e1`; then reply lists the report of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>LIBRARY: a second report for an execution is a duplicate |
| reply lists both | unknown<br>execution waiting<br>report waiting | reply lists both | handed out, reported | fills: e1 +fee | then reply lists both of `e1` | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>[Commission report timing and values](wire-facts/orders.md#commission-report-timing-and-values) |
| memory drops a handed-out id | handed out, no report<br>handed out, reported | eviction | unknown | nothing | execution of `e1`; expiry; then eviction of `e1` | LIBRARY: the matcher remembers a bounded number of handed-out ids |
| memory keeps what waits | unknown<br>execution waiting<br>report waiting | eviction | same | nothing | execution of `e1`; then eviction of `e1` | LIBRARY: the matcher remembers a bounded number of handed-out ids |

### Combo executions

For each fill of a combo, TWS sends an execution for the combo and one for each leg, and a report
for each leg and none for the combo
([Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)).
A matcher told the combo with `add_combo` returns one `Fill` for it, whose `legs` hold the leg
fills, once every leg has filled its ratio times the combo quantity. `pair_executions` assembles
the combo fills of a reply without `add_combo`. A combo the matcher was not told about arrives
as separate fills.

Each row is a sequence of arrivals on a new matcher, with the combo-level execution (`combo`),
two legs (`leg 1` and `leg 2`, ratio 1), and a later revision of leg 1 (`leg 1 revision`). The
test plays the arrivals and compares what each returns, as text, and the state of every id
afterwards. It also checks that a call before the expiry changes nothing after each arrival of
each sequence. Beside the states above, an id is in one of these:

- `held`: the matcher holds the fill with its combo and without a report. This is a combo-level
  execution, or a leg whose rule expects no report.
- `held, reported`: the matcher holds the fill with its report until the combo is complete or
  expires.
- `superseded, no report`: a later revision of the leg replaced the execution when the matcher
  returned the combo, and no report for it had come. The first report for it is a `Duplicate`
  that logs a spec gap, and the state becomes `superseded, reported`.
- `superseded, reported`: the same, with its report seen. A report for it is a `Duplicate` and
  logs nothing.

`ComboPending` is the answer to a report for a held part of a combo that is not complete. The
fill of a combo lists its legs in the order they joined it, which is the order of their reports
when the legs waited for them. An expiry hands out every part of a combo at once, with the legs
that came.

| Rule | Combo | Arrivals | Each arrival returns | Afterwards | Evidence |
| --- | --- | --- | --- | --- | --- |
| recorded order | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. leg 1 report<br>5. leg 2 report | 1. nothing<br>2. nothing<br>3. nothing<br>4. ComboPending<br>5. Paired: combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| reports in the other order | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. leg 2 report<br>5. leg 1 report | 1. nothing<br>2. nothing<br>3. nothing<br>4. ComboPending<br>5. Paired: combo [leg 2 +fee, leg 1 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | LIBRARY: the matcher assembles a combo whatever order its reports arrive in<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| first report before the second leg's execution | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 1 report<br>4. leg 2 execution<br>5. leg 2 report | 1. nothing<br>2. nothing<br>3. ComboPending<br>4. nothing<br>5. Paired: combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | LIBRARY: the matcher assembles a combo whatever order its reports arrive in<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| reports before the legs | announced | 1. combo execution<br>2. leg 1 report<br>3. leg 2 report<br>4. leg 1 execution<br>5. leg 2 execution | 1. nothing<br>2. Waiting<br>3. Waiting<br>4. nothing<br>5. fill combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the matcher assembles a combo whatever order its reports arrive in<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| reports before all executions | announced | 1. leg 1 report<br>2. leg 2 report<br>3. combo execution<br>4. leg 1 execution<br>5. leg 2 execution | 1. Waiting<br>2. Waiting<br>3. nothing<br>4. nothing<br>5. fill combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the matcher assembles a combo whatever order its reports arrive in<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| legs before the combo-level execution | announced | 1. leg 1 execution<br>2. leg 2 execution<br>3. leg 1 report<br>4. leg 2 report<br>5. combo execution | 1. nothing<br>2. nothing<br>3. ComboPending<br>4. ComboPending<br>5. fill combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| a leg that expects no report | announced | 1. combo execution<br>2. leg 1 execution, no report expected<br>3. leg 2 execution<br>4. leg 2 report | 1. nothing<br>2. nothing<br>3. nothing<br>4. Paired: combo [leg 1, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, no report<br>leg 2: handed out, reported | [`exercise_options` replies](wire-facts/orders.md#exercise_options-replies)<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| a report for the combo-level execution | announced | 1. combo execution<br>2. combo report<br>3. leg 1 execution<br>4. leg 2 execution<br>5. leg 1 report<br>6. leg 2 report | 1. nothing<br>2. ComboPending<br>3. nothing<br>4. nothing<br>5. ComboPending<br>6. Paired: combo +fee [leg 1 +fee, leg 2 +fee] | combo: handed out, reported<br>leg 1: handed out, reported<br>leg 2: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| not announced | not announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. leg 1 report<br>5. leg 2 report | 1. fill combo<br>2. nothing<br>3. nothing<br>4. Paired: leg 1 +fee<br>5. Paired: leg 2 +fee | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: a combo the matcher was not told about comes as separate fills |
| expiry after the combo-level execution | announced | 1. combo execution<br>2. expiry | 1. nothing<br>2. unpaired fills: combo | combo: handed out, no report | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| expiry after the first leg | announced | 1. combo execution<br>2. leg 1 execution<br>3. expiry | 1. nothing<br>2. nothing<br>3. unpaired fills: combo [leg 1] | combo: handed out, no report<br>leg 1: handed out, no report | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| expiry after both legs | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. expiry | 1. nothing<br>2. nothing<br>3. nothing<br>4. unpaired fills: combo [leg 1, leg 2] | combo: handed out, no report<br>leg 1: handed out, no report<br>leg 2: handed out, no report | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| expiry after the first report, then the second report | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. leg 1 report<br>5. expiry<br>6. leg 2 report | 1. nothing<br>2. nothing<br>3. nothing<br>4. ComboPending<br>5. unpaired fills: combo [leg 1 +fee, leg 2]<br>6. Late | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| expiry after the combo is complete | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. leg 1 report<br>5. leg 2 report<br>6. expiry | 1. nothing<br>2. nothing<br>3. nothing<br>4. ComboPending<br>5. Paired: combo [leg 1 +fee, leg 2 +fee]<br>6. nothing | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| reports only | announced | 1. leg 1 report<br>2. leg 2 report<br>3. expiry | 1. Waiting<br>2. Waiting<br>3. unpaired reports: leg 1, leg 2 | leg 1: unknown<br>leg 2: unknown | [Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| a leg expires before the combo-level execution | announced | 1. leg 1 execution<br>2. expiry<br>3. combo execution<br>4. expiry | 1. nothing<br>2. unpaired fills: leg 1<br>3. nothing<br>4. unpaired fills: combo | combo: handed out, no report<br>leg 1: handed out, no report | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| put back a leg handed out with its combo | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. expiry<br>5. put back leg 1<br>6. leg 1 report<br>7. expiry | 1. nothing<br>2. nothing<br>3. nothing<br>4. unpaired fills: combo [leg 1, leg 2]<br>5. taken back<br>6. ComboPending<br>7. unpaired fills: leg 1 +fee | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, no report | LIBRARY: put_back takes back only an execution handed out without a report |
| reply, not announced | not announced | 1. reply with combo execution, leg 1 execution, leg 2 execution, leg 1 report, leg 2 report | 1. fills: combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>[Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions) |
| reply, announced | announced | 1. reply with combo execution, leg 1 execution, leg 2 execution, leg 1 report, leg 2 report | 1. fills: combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>[Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions) |
| reply without the last report, then the report | not announced | 1. reply with combo execution, leg 1 execution, leg 2 execution, leg 1 report<br>2. leg 2 report | 1. unpaired fills: combo [leg 1 +fee, leg 2]<br>2. Late | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>[Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions) |
| reply after live parts | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 2 execution<br>4. leg 1 report<br>5. reply with combo execution, leg 1 execution, leg 2 execution, leg 1 report, leg 2 report | 1. nothing<br>2. nothing<br>3. nothing<br>4. ComboPending<br>5. fills: combo [leg 1 +fee, leg 2 +fee] | combo: handed out, no report<br>leg 1: handed out, reported<br>leg 2: handed out, reported | [Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills)<br>[Combo (BAG) executions and commissions](wire-facts/orders.md#combo-bag-executions-and-commissions) |
| a revision replaces a reported leg | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 1 report<br>4. leg 1 revision execution<br>5. leg 1 revision report<br>6. leg 2 execution<br>7. leg 2 report<br>8. leg 1 report<br>9. leg 1 report | 1. nothing<br>2. nothing<br>3. ComboPending<br>4. nothing<br>5. ComboPending<br>6. nothing<br>7. Paired: combo [leg 1 revision +fee, leg 2 +fee]<br>8. Duplicate<br>9. Duplicate | combo: handed out, no report<br>leg 1: superseded, reported<br>leg 2: handed out, reported<br>leg 1 revision: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| a revision replaces a leg with no report | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 1 revision execution<br>4. leg 1 revision report<br>5. leg 2 execution<br>6. leg 2 report<br>7. leg 1 report<br>8. leg 1 report | 1. nothing<br>2. nothing<br>3. nothing<br>4. ComboPending<br>5. nothing<br>6. Paired: combo [leg 1 revision +fee, leg 2 +fee]<br>7. Duplicate; spec gap<br>8. Duplicate | combo: handed out, no report<br>leg 1: superseded, reported<br>leg 2: handed out, reported<br>leg 1 revision: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| a revision replaces a leg while the other leg is reported | announced | 1. combo execution<br>2. leg 2 execution<br>3. leg 2 report<br>4. leg 1 execution<br>5. leg 1 revision execution<br>6. leg 1 revision report<br>7. leg 1 report | 1. nothing<br>2. nothing<br>3. ComboPending<br>4. nothing<br>5. nothing<br>6. Paired: combo [leg 2 +fee, leg 1 revision +fee]<br>7. Duplicate; spec gap | combo: handed out, no report<br>leg 1: superseded, reported<br>leg 2: handed out, reported<br>leg 1 revision: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: a combo is handed out when every leg has filled its ratio times the combo quantity |
| a revision replaces a reported leg at the expiry | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 1 report<br>4. leg 1 revision execution<br>5. leg 1 revision report<br>6. expiry<br>7. leg 1 report | 1. nothing<br>2. nothing<br>3. ComboPending<br>4. nothing<br>5. ComboPending<br>6. unpaired fills: combo [leg 1 revision +fee]<br>7. Duplicate | combo: handed out, no report<br>leg 1: superseded, reported<br>leg 1 revision: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| a revision replaces a leg with no report at the expiry | announced | 1. combo execution<br>2. leg 1 execution<br>3. leg 1 revision execution<br>4. leg 1 revision report<br>5. expiry<br>6. leg 1 report<br>7. leg 1 report | 1. nothing<br>2. nothing<br>3. nothing<br>4. ComboPending<br>5. unpaired fills: combo [leg 1 revision +fee]<br>6. Duplicate; spec gap<br>7. Duplicate | combo: handed out, no report<br>leg 1: superseded, reported<br>leg 1 revision: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>LIBRARY: the expiry takes what has waited at least max_wait |
| reply with a revision, twice | not announced | 1. reply with combo execution, leg 1 execution, leg 1 report, leg 1 revision execution, leg 1 revision report, leg 2 execution, leg 2 report<br>2. reply with combo execution, leg 1 execution, leg 1 report, leg 1 revision execution, leg 1 revision report, leg 2 execution, leg 2 report | 1. fills: combo [leg 1 revision +fee, leg 2 +fee]<br>2. nothing | combo: handed out, no report<br>leg 1: superseded, reported<br>leg 2: handed out, reported<br>leg 1 revision: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>[Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills) |
| reply with a revision and no report for the replaced leg | not announced | 1. reply with combo execution, leg 1 execution, leg 1 revision execution, leg 1 revision report, leg 2 execution, leg 2 report<br>2. reply with leg 1 report<br>3. reply with leg 1 report | 1. fills: combo [leg 1 revision +fee, leg 2 +fee]<br>2. nothing; spec gap<br>3. nothing | combo: handed out, no report<br>leg 1: superseded, reported<br>leg 2: handed out, reported<br>leg 1 revision: handed out, reported | ASSUMED: [observe combo fills with a raw capture for corrections, a leg before its combo-level execution, and a combo-level report](block-issues.md#observe-combo-fills-with-a-raw-capture-for-corrections-a-leg-before-its-combo-level-execution-and-a-combo-level-report)<br>[Executions: request id on replies and live fills](wire-facts/orders.md#executions-request-id-on-replies-and-live-fills) |

