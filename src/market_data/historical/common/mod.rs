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
