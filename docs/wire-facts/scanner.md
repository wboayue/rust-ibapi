# Scanner wire facts

Scanner subscriptions and their data rows. Format: [README](README.md).

### `distance`, `benchmark` and `projection` are absent

*Live 2026-11-15 20:30 ET weekend (Sunday evening), paper, server 226; #1234.*

- `reqScannerSubscription`, 10 rows each:
  - stocks (`STK`, `STK.US.MAJOR`): `MOST_ACTIVE`, `TOP_PERC_GAIN`, `HIGH_OPT_IMP_VOLAT`
  - bonds (`BOND`, `BOND.US`): `HIGH_BOND_ASK_YIELD_ALL`, `FAR_MATURITY_DATE`
- In all 50 `ScannerDataElement`s, proto tags 4 (`distance`), 5 (`benchmark`) and 6
  (`projection`) were absent. Stock rows were read through the decoder; bond rows were decoded
  from a raw capture. `combo_key` was absent too.
- This matches the proto comments ("Internal use only", "Always returns an empty string"). The
  C# client still forwards all three to `EWrapper.scannerData`, documented only as "according
  to query".
- **Not probed:** futures scans (`FUT.US` `MOST_ACTIVE` drew 492, missing market-data
  permissions), options and combo/EFP scans, scans with filter tag-values, RTH.

### Bond scans send 165 before their rows

*Live 2026-11-15 20:30 ET weekend (Sunday evening), paper, server 226.*

- Both bond scans above sent error 165 "Historical Market Data Service query message:10 out of
  18957 items retrieved" on the request id, then the `ScannerData` frame with all 10 rows.
- TWS goes on with the scan, so 165 is informational here as in its other forms ("no items
  retrieved", the HMDS farm connecting). The crate classifies every 165 as a `Warning` (#1237);
  before that, this text ended the subscription with `Err` and the rows were dropped. Stock scans
  sent no 165.
- **Not probed:** whether later refreshes of a bond scan repeat the 165, other instruments, RTH.
  Also not probed: a 165 as the *only* answer to a one-shot (`head_timestamp`, `histogram_data`,
  `historical_schedule`, `historical_ticks`). With 165 a warning, such a call would wait for an
  answer until the one-shot bound (30 minutes by default for these downloads)
  runs out. Every 165 seen so far was followed by data or an end marker.

### Scanner required fields and maturity filters

*Live 2026-11-15 weekend (Sunday 08:08 and 12:03 ET), paper, server 226; #1363.*

- No instrument → 162 "Historical Market Data Service error message:No instrument specified".
  No location → accepted, rows returned. No scan code → 162 "... Scanner type with code null is
  disabled."
- Bond scan (instrument BOND, location BOND.US, scan NEAR_MATURITY_DATE, `numberOfRows` 5):
  no maturity filter → 165 "5 out of 18957 items retrieved"; `maturityDateAbove` `20300101` /
  `maturityDateBelow` `20351231` → "5 out of 6952 items retrieved", so `YYYYMMDD` is applied.
- `01/2030`, `4` / `10`, `2030-01-01`, `203001` and `garbage` each → 162 "... Invalid Maturity
  Date Filter". The scanner parameters XML describes `maturityDateAbove` as "Interval in years
  or date in the form mm/yyyy (or yyyymmdd)"; only the last form was accepted.
- `market_cap_above` 1e12 with TOP_PERC_GAIN → 165 "no items retrieved".
- This is why `ScannerSubscription::new` takes the instrument and the scan code, `location_code`
  stays optional, and the maturity dates are `time::Date`s sent as `YYYYMMDD`.
- **Not probed:** other date-valued filters.

### Scanner row count

*Live 2026-11-29 23:46 ET (Sunday night), paper, server 226; #1383.*

- `STK` / `STK.US.MAJOR` / `MOST_ACTIVE` and `BOND` / `BOND.US` / `NEAR_MATURITY_DATE`, one
  request per `numberOfRows`, first `ScannerData` frame counted:
  - absent → 50 rows; `-1` → 50 rows. The bond scan's 165 read "50 out of 18896 items
    retrieved" for both.
  - `1` → 1, `10` → 10, `50` → 50; `51`, `100` and `2147483646` → 50. TWS caps a scan at 50 rows.
  - `0`, `-2`, `-50` and `-2147483648` → 162 "Historical Market Data Service error
    message:Invalid response size limit".
- The C# client defaults `NumberOfRows` to `-1` and sends it; leaving the field absent gets the
  same rows. This is why `number_of_rows` is `Option<u16>` with `None` left off the wire, and
  why `scanner_subscription` rejects `Some(0)`.
- **Not probed:** `2147483647` (`i32::MAX`, which 5.x left off the wire; 6.0 can't send a count
  above `u16::MAX`), whether the 50-row cap differs by account type or subscription, RTH, refreshes after
  the first frame.

### Row fields: bond rows carry no `market_name`

*Live 2026-11-15 weekend (Sunday 08:08 and 12:03 ET), paper, server 226.*

- `reqScannerSubscription`, the `ScannerDataElement`s of the `ScannerData` frames, 5 rows per
  scan:
  - two stock scans (`STK`, `MOST_ACTIVE`, with and without a location code), 10 rows:
    `rank`, `contract` and `market_name`. `market_name` equalled the contract's
    `trading_class` in all 10 (`SCM`, `NMS`, `SOXL`).
  - three bond scans (`BOND`, `BOND.US`, `NEAR_MATURITY_DATE`), 15 rows: `rank` and `contract`
    only.
  - `combo_key` was absent in all 25.
- A row holds nothing else the crate decodes, so `ScannerData` carries `contract`,
  `market_name: Option<String>` and `combo_key: Option<String>`, not a `ContractDetails`.
- **Not probed:** futures and option scans (not requested in these runs; `FUT.US` drew 492 in
  the #1234 run) and combo/EFP scans, so what a `combo_key` holds is unknown.
