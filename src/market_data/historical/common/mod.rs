pub(crate) mod bar_pages;
pub(super) mod decoders;
pub(super) mod encoders;
pub(crate) mod tick_pages;

#[cfg(test)]
pub(crate) mod test_tables;

use time::OffsetDateTime;

use crate::market_data::historical::WhatToShow;
use crate::Error;

/// Validate preconditions for historical_data requests. A non-positive `Duration` is checked
/// in `encoders::encode_request_historical_data`, which every request goes through.
pub(crate) fn validate_historical_data(end_date: Option<OffsetDateTime>, what_to_show: WhatToShow) -> Result<(), Error> {
    // TWS answers SCHEDULE with a HistoricalSchedule frame, which no bar decoder reads, so the
    // request would wait out its timeout (live: 2026-12-02, paper, server 226).
    if what_to_show == WhatToShow::Schedule {
        return Err(Error::InvalidArgument(
            "historical_data: WhatToShow::Schedule is answered with a schedule, not bars; use historical_schedule".into(),
        ));
    }
    if end_date.is_some() && what_to_show == WhatToShow::AdjustedLast {
        return Err(Error::InvalidArgument(
            "end_date must be None when requesting WhatToShow::AdjustedLast.".into(),
        ));
    }

    Ok(())
}

/// Validate a keep-up-to-date (`subscribe_with_updates`) request on top of
/// [`validate_historical_data`]. TWS refused `AGGTRADES` with live updates (321 "Source price not
/// supported with live updates") on every type tried (crypto, stocks, futures, forex), with
/// nothing after it, so it is rejected for every security type
/// (`docs/wire-facts/market-data.md#10299-whattoshow-substitution`).
pub(crate) fn validate_historical_data_updates(end_date: Option<OffsetDateTime>, what_to_show: WhatToShow) -> Result<(), Error> {
    validate_historical_data(end_date, what_to_show)?;
    if what_to_show == WhatToShow::AggTrades {
        return Err(Error::InvalidArgument(
            "historical_data().subscribe_with_updates(): TWS refuses WhatToShow::AggTrades with live updates (error 321); use WhatToShow::Trades, which streams crypto too".into(),
        ));
    }
    Ok(())
}
