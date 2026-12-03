# Wire facts

What TWS actually sends and accepts, observed against a live gateway. IBKR docs, the C#
reference client and field names have each been wrong or stale; an entry here is the evidence
behind a decoder, encoder, or rustdoc decision.

| File | Covers |
|---|---|
| [protocol.md](protocol.md) | Connection, request ids, cancels, end markers, farm notices, internet cuts, TWS restarts, a TWS stall |
| [orders.md](orders.md) | Order placement, echoes, status, executions, completed orders, orders across internet cuts and TWS restarts |
| [contracts.md](contracts.md) | Contract details, option chains |
| [market-data.md](market-data.md) | Generic ticks, option computations, tick types, bar volume, historical bars, size presence, bars across an internet cut, depth rows, rates and refusals |
| [accounts.md](accounts.md) | Positions, PnL, account updates by model, account summary tags, positions and PnL across internet cuts, exchange fields on positions and executions |
| [news.md](news.md) | Historical news, tick news, articles |
| [scanner.md](scanner.md) | Scanner subscription rows and notices |

## Entry format

```markdown
### <field or behavior>

*Live <YYYY-MM-DD> <session: RTH / off-hours / overnight / weekend>, paper, server <N>; <PRs/issues>.*

- What was sent, what came back (frames, error codes, values).
- What it settles, and what the docs or C# claimed if they differ.
- **Not probed:** what the run could not observe.
```

Rules:

- Every entry carries date, session and server version. A fact from server 220 may not hold
  at 226; re-probe before relying on an old one for a new decision.
- Record what was **not** observed. "Unverified" stops the next reader from treating a gap
  as confirmed.
- A fact that changes how a caller uses an API also goes in that item's rustdoc. This file
  keeps the evidence; rustdoc keeps the instruction.
- Superseded by a later probe: rewrite the entry, keep the old result as one line under it.
- Only observed results go here. A check still waiting on market hours is not an entry.
- Rule nodes and rustdoc cite an entry by its heading anchor, e.g.
  `docs/wire-facts/protocol.md#request-id-range`.

How to run a probe: the `/live-probe` skill ([`.claude/skills/live-probe`](../../.claude/skills/live-probe/SKILL.md)).
