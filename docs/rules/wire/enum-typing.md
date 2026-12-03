---
id: enum-typing
title: Verify the wire before typing a String field as an enum
cluster: wire
status: active
triggers:
  - typing a String field as an enum
  - a decoder falls back to T::default() on a missing field
  - adding a FromStr impl for a wire value
symbols: [parse_required, parse_optional, FromStr, impl_wire_enum, impl_wire_code, Error::Parse, Unknown]
related: [proto-only-decoding, fixture-builders, modernize-touched-modules]
precedents: ["#518", "#556", "#558", "#559", "#647", "#774", "#822", "#825", "#829", "#832", "#827", "#855", "#1070", "#1071", "#1180", "#1218", "#1220", "#1222", "#1233", "#1238", "#1245", "#1253", "#1254", "#1258", "#1261", "#1302", "#1303", "#1330", "#1364", "#1375", "#1362", "#1376", "#1453", "#1507"]
---

Before typing a `String` field as an enum, **verify the wire actually carries enumerated
values** — grep captured-wire fixtures and check the C# reference at
`/Users/wboayue/projects/tws-api/source/csharpclient/client/`. Field-name resemblance to a known
vocabulary is misleading. If fixtures and C# disagree or are silent, probe the paper gateway with
the `/live-probe` skill ([`.claude/skills/live-probe`](../../../.claude/skills/live-probe/SKILL.md)).

Once verified: strict enum, `Display` round-trips to the IB wire string, `FromStr` returns
`Result<_, Error>`. For shape-identical enums, `impl_wire_enum!` (`src/macros.rs`) generates
`Display`, `FromStr<Err = Error>` and `ToField` from an `as_str` + `from_wire` table. Decode with
the generic helpers in `src/proto/decoders.rs` — no per-field wrapper:

```rust
parse_required::<OrderStatusKind>(proto.status.as_deref(), "status")?   // -> Result<T, Error>
parse_optional::<OptionRight>(proto.right.as_deref())?                  // -> Result<Option<T>, Error>
```

**Missing input is `Error::Parse`, never `T::default()`** — for a field the wire always carries.
Where the reference client treats an absent field as unset and still delivers the frame (`tif`,
#822: `EDecoderUtils` assigns it only if `HasTif`; `sec_type`, #855: `decodeContract` only if
`HasSecType`), absent or empty decodes to the field's unset value (`Order::default().tif`; `None` for
`Contract::security_type`, #1330); only a direct `"".parse()` is `Error::Parse`.

**An unrecognized value on a streaming path parses as `Unknown(String)`.** A parse failure there
terminates the subscription, so a value IBKR adds later must not become an outage: use
`impl_wire_enum!(Name, fallback Unknown)`; the macro accepts no other variant name. Empty still errors. Matching stays exact and
case-sensitive (a case variant lands in `Unknown`, never coerced). The enum stays exhaustive so
the compiler points callers at the new arm; the payload variant costs `Copy` and makes `as_str`
return `&str`. No decode-time log — callers own the signal (`docs/migration-4.0.md` §9).
Outbound-only enums stay closed: the caller picks the value, so there is nothing unrecognized to
keep. The exception is an outbound id list IB keeps extending (generic tick ids): an open newtype
over the number with associated constants for the known ids (`GenericTick(u16)`,
`GenericTick::RT_VOLUME`), so a caller can send an id the crate has no constant for. TWS answers
a wrong id with 321. A one-shot field is open too: a hard error fails the call and discards the rest of the
frame (#1233).

**Serde is the wire form, never a derive** (#1245). `impl_wire_enum!` generates `Serialize`,
`Deserialize` and the `utoipa` schema (`String`, or `i32` for the integer form, with `enum` set for
a closed enum) on every arm, so the
JSON is the wire string and an open enum's `Unknown("X")` is `"X"`, not the derived
`{"Unknown":"X"}`. `impl_wire_code!` does the same with a bare integer. An enum built with either
macro must not derive them; the impls conflict, so a stray derive fails to compile. A closed enum
whose `as_str` spells an integer code (`FaDataType`, `ServerLogLevel`) takes
`impl_wire_enum!(Name, integer { .. })`, which serializes the number. An enum with hand-written
`Display` / `FromStr` that round-trip the wire string (historical `WhatToShow`, `BarSize`) invokes
`impl_wire_string_serde!` directly. **A closed enum lists every variant in the invocation**
(`impl_wire_enum!(Action { Buy, Sell, SellShort, SellLong })`): its schema's `enum` is each
variant's serialized value, and an exhaustive `match` over the list fails to compile when a variant
is missing (#1303). An open enum's schema lists nothing, since it accepts codes it doesn't model.

## Why

A silent `T::default()` masks an incomplete TWS response: the field reads as plausible, the
monitoring loop sees no error, and the subscription waits for state that already arrived malformed.

The wire is not what field names suggest. `OrderState.completed_status` sounds enumerated; it
carries free-form text like `"Cancelled by Trader"`. Typing strictly from the name produces a
decoder that rejects valid data.

When a new strict decoder rejects an existing test fixture, **don't broaden `FromStr` to accept
the literal.** Check `/Users/wboayue/projects/tws-api/samples/` first: #559's `right: "?"` was a
VB sample app's display fallback (`appendNonEmptyString(.., contract.Right, "?")`), never real
wire. Display helpers and `*_PLACEHOLDER` constants say nothing about the wire; decoder reads
(`ReadString`, `decodeString`) do. No wire evidence for the literal → fix the fixture.

If a decode helper's signature doesn't fit the new call site, change it in a precursor PR first;
see [modernize touched modules](../workflow/modernize-touched-modules.md).

## Integer-coded enums

A field arriving as an `i32` code (`Liquidity`, `OcaType`, `TriggerMethod`, ...) has no
missing/empty half; the proto default is a real code. **`From<i32>` never coerces an unrecognized
code to a known variant**: add an `Unknown(i32)` variant and make `From<i32>` total, returning
`Unknown(code)` outside the table. Each also implements `From<T> for i32`, since `value as i32`
no longer compiles with a payload variant. `impl_wire_code!` (`src/macros.rs`) generates both from
one table (#1180), plus serde as the bare code. `Unknown(i32)` keeps `Copy`. There is no closed
`TryFrom<i32>` form for streaming paths.

**One-shot fields take the same shape.** `ArticleType` (`news_article`) used to decode closed,
returning `Error::Parse` for an unmodeled code (#1070, superseded). That failed the call and discarded a body the caller
could still use, so it is now open like every other integer-coded enum (#1233). An error suits a frame
that can't be used at all; an unmodeled code in one field isn't that.

**The wire code lives in the `impl_wire_code!` table, not a discriminant.** No `#[repr(i32)]`, no
`Foo = 0` on the enum: with a payload variant nothing reads the discriminant, so it is decoration a
reader takes for the source of truth, and `#[repr(i32)]` is an ABI commitment buying nothing. The
macro writes both directions from one `Variant = code` list, so they cannot disagree; a variant
missing from it is a non-exhaustive-match error. Document the code on each variant
(``Wire code `0`.``); `wire_code_docs_match_impl_wire_code_tables` (`src/macros_tests.rs`) fails
when a doc and its table row disagree. A table too large to keep in step by hand (`TickType`,
112 codes, also carrying a field name and display text) is one private `macro_rules!` table that
generates the enum, both `From` impls and the rest, with the wire-code doc appended per variant (#1071).

**Check `Order.proto` for the field before giving it this shape.** `AuctionStrategy` was typed "for
uniformity" in #825 on a field the proto `Order` does not carry (IBKR's `Order.proto` has no
`auctionStrategy`; `EClientUtils.createOrderProto` never sets one; `grep -rn auction_strategy
src/proto/` finds nothing). It was unreachable both ways, and was deleted with the `Order` field and
`auction_limit`'s fourth parameter (#828). Uniformity with a sibling enum is not evidence a field
exists.

## Required tests

- Both `None` and `Some("")` produce `Err(Error::Parse { .. })` for required fields, or `Ok(None)` for
  optional ones.
- A `Display` / `FromStr` round-trip over the full variant table, plus a `modeled_index` guard (an
  exhaustive match, so a new variant without a table row fails to compile — see
  `all_tifs_covers_every_variant`).
- Open enum: an unrecognized string parses as `Unknown(raw)` and round-trips unchanged; empty still
  errors; a stream survives a frame carrying it (`order_update_stream_survives_unknown_status`).
- Integer-coded enum: `check_wire_code_round_trip` over the code table plus `Unknown(code)` rows
  (it probes every unlisted code in `-8..=64` and asserts each lands on `Unknown`), and a decoder
  test with an out-of-table code (`decode_order_preserves_unknown_integer_codes`).

## Precedents

Shipped-outcome ledger: `docs/migration-3.0.md` §5, §9–§12, §23, §29, §30;
`docs/migration-4.0.md` §2, §9, §13–§15; `docs/migration-5.0.md` §1, §7;
`docs/migration-6.0.md`: [`ComboLegOpenClose`](../../migration-6.0.md#combolegopenclose-and-marketdatatype-keep-unrecognized-codes),
[`ArticleType`](../../migration-6.0.md#articletype-keeps-unrecognized-codes),
[`TickType::Unknown`](../../migration-6.0.md#ticktypeunknown-carries-the-tick-id),
[fund enums](../../migration-6.0.md#fund-enums-keep-unknown-values-their-fields-are-option),
[`OrderType`](../../migration-6.0.md#orders-order-type-fields-are-optionordertype-not-string),
[`AdjustableTrailingUnit`](../../migration-6.0.md#orderadjustable_trailing_unit-is-an-adjustabletrailingunit),
[`ShortSaleSlot`](../../migration-6.0.md#combolegshort_sale_slot-and-orderdelta_neutral_short_sale_slot-are-shortsaleslot),
[`OrderOpenClose`](../../migration-6.0.md#the-hedges-openclose-is-optionorderopenclose). Consult it rather than
re-deriving which fields were converted.

- #518 — established the pattern (`OrderStatus.status` → `OrderStatusKind`).
- #556, #558 — the generic `parse_required` / `parse_optional` shape.
- #558 — precursor: the helpers took `Option<&str>` before their first text-side consumer.
- #559 — the `right: "?"` fixture-vs-wire lesson.
- #647 — `FundamentalReportType`: docs listed six values, TWS accepted four (module since removed,
  migration-3.0 §34).
- #774 — one unrecognized `OrderStatus` string terminated every order stream; opened
  `OrderStatusKind` with `Unknown(String)` via the macro's `fallback` form.
- #822 — `TimeInForce`: `_ => Day` on an infallible `From<&str>` reported and sent every GTX order
  as a day order, with nothing to observe. Opened via `fallback Unknown`; absent/empty collapses to
  the struct default because upstream omits the field.
- #825 — the rest of `src/orders`: inherent `from(&str)` methods moved onto `impl_wire_enum!`
  (`Action` closed; `Rule80A`, `OrderOpenClose` open); seven coercing `From<i32>` impls took the
  `Liquidity` shape. A missing `action` became `Error::Parse` rather than `Buy` — unlike `tif`, it
  has no unset state upstream.
- #829 — review follow-up and counter-example: dropped #825's `#[repr(i32)]` + discriminants
  (copied faithfully from `Liquidity`, still wrong); found `AuctionStrategy`'s claimed caller had no
  setter; made `_every_wire_code` test names true with the `Unknown`-constructor probe. Copying a
  precedent is not checking it still earns its shape.
- #827 — `OrderCondition`: an unmodeled type decoded as `Price(PriceCondition::default())`, so
  re-placing the order sent TWS a different condition. When a discriminator selects a *message
  shape*, `Unknown(code)` is not enough: `Unknown(UnknownCondition)` carries the code plus every wire
  field as `Option`, so encode(decode(p)) == p except an absent conjunction flag (returns as
  `Some(true)`). Absent `type` is `Error::Parse`. The panicking `From<i32> for OrderCondition` was
  removed.
- #855 — `SecurityType` onto `impl_wire_enum!(SecurityType, fallback Other)` (`Unknown` since #1507). `sec_type` is the
  #822-style exception: requiring it would end every stream carrying a contract without one (the
  failure #840 fixed). The `ContractData` decoder takes `required` (`src/proto/decoders.rs`) for
  both submessages, as `EDecoder.cs` drops such a frame.
- #1180 — `impl_wire_code!` replaced the hand-written `From` impls on 13 integer-coded enums (11
  two-way pairs, each listing its table twice, and 2 one-way) with one `Variant = code` table per
  enum; `wire_code_docs_match_impl_wire_code_tables` keeps the variant docs in step.
- #1220 — `Order::order_type`, `adjusted_order_type` and `delta_neutral_order_type` became
  `Option<OrderType>` (open, `fallback Unknown`). TWS echoes the string `"None"` for an unset
  adjusted or delta-neutral type (`docs/wire-facts/orders.md`), so the decoder maps `""` and
  `"None"` to `None` before `FromStr`, which keeps the bare `"None"` as `Unknown("None")`.
- #1222 — wire-string serde for open enums moved from hand-written impls to
  `impl_wire_enum!(Name, fallback Unknown, serde)`.
- #1245 — one serde convention: every `impl_wire_enum!` / `impl_wire_code!` enum serializes in its
  wire form, the `serde` opt-in arms are gone, and `TickType` (`impl_wire_code!(@serde ..)`),
  `MarketDataType`, `Liquidity` and `OptionExerciseType` gained serde. Fields retyped from `i32`
  (`DepthOperation`, `BulletinType`, `AdjustableTrailingUnit`) got their 5.x numeric JSON back.
  `BarSize` stayed out (#1302): its `FromStr` parses variant names, not the `Display` wire text.
- #1302 — `BarSize::from_str` gained the wire text (`"5 mins"`) beside the variant names, so it
  round-trips `Display` and took `impl_wire_string_serde!`; keeping the names as aliases kept
  5.x JSON loading. Realtime `WhatToShow` moved onto `impl_wire_enum!`.
- #1303 — closed-enum schemas list their codes. The variant list lives in the macro invocation,
  checked by a generated exhaustive `match`, rather than a `const ALL` the issue suggested: a
  hand-kept array compiles with a variant missing. That writes a closed enum's variants a fourth
  time (declaration, `as_str`, `from_wire`, list); folding the tables into the macro, as
  `impl_wire_code!` does, was not taken, to keep them plain Rust ([macros last resort](../style/macros-last-resort.md)).
  The two `WhatToShow`s register as `HistoricalWhatToShow` / `RealtimeWhatToShow` (`as "Name"`),
  since one component name would make either code list constrain the other's fields.
- #1233 — counter-example to #1070: `ArticleType` reopened with `Unknown(i32)` on
  `impl_wire_code!`. Decoding closed on a one-shot failed `news_article` and discarded the body;
  the one-shot exception to the open shape is retired.
- #1330 — revises #855's unset value: an absent `sec_type` decodes to `None` on
  `Contract::security_type: Option<SecurityType>`, not `Other("")`, and `SecurityType` lost its
  `Default` (`Stock`), which had made a builder with no type send `STK`. The frame still decodes.
  Live: TWS resolves a `conId` without a `secType` and rejects a symbol lookup without one (321),
  so `None` on the wire replaces the default with a loud error.
- #1364 — exception to the verify step: `Order::delta_neutral_open_close` became
  `Option<OrderOpenClose>` on C#'s doc comment ("an Open or a Close order"; the field is a plain
  `string`) and the typed sibling `open_close` alone. No capture shows a value: live TWS only
  omitted the field (`docs/wire-facts/orders.md`). The open enum stood in for that evidence, since
  an unmodeled code decodes as `Unknown(raw)` and is sent back unchanged. Weaker than a capture;
  re-check if a live value ever disagrees.
- #1375 — confirms #1364 live: a hedged VOL what-if sent `delta_neutral_open_close` `O` and TWS
  echoed `O` (`docs/wire-facts/orders.md`). The field is now `DeltaNeutralHedge::open_close`.
- #1362 — outbound exception: generic tick ids became `GenericTick(u16)` with associated
  constants, not a closed enum, since IB adds ids and a caller must be able to send one the crate
  lacks. Text is no longer accepted, so a misspelt name is a compile error; a wrong number still
  draws 321.
- #1376 — counter-example to wire-code serde: `ShortSaleSlot` took in its coupled designated
  location (`ThirdParty { designated_location }`, like `HedgeShortSale`), so it lost
  `impl_wire_code!` and serializes as the variant. Live probe: a non-institutional account clears
  an order's slot and rejects a leg's with 321/346; a location was never echoed.
- #1453 — six `config()` string fields (`logging_level`, `encode_api_messages`,
  `send_instrument_timezone`, `auto_logoff_type`, `auto_logoff_period`, `default_action`) became
  open enums on the proto comments' vocabularies after a live read found every value within them
  (`docs/wire-facts/protocol.md`). Open although the read is one-shot, because `update_config`
  writes the config back: an unmodeled value must return unchanged. `clearing_intent` stayed a
  `String`: TWS accepted any value and echoed `IB`, so the wire gave no vocabulary to type.
- #1507 — `SecurityType::Other(String)` became `SecurityType::Unknown(String)`, the catch-all name
  of the other 14 `fallback` enums (`git grep -h -o -E 'impl_wire_enum!\(\w+, fallback \w+\)' --
  src`). No serde change: the variant serializes as its wire string (#1245).
