//! [`GenericTick`], the id of a generic tick request (`genericTickList` of `reqMktData`).

use std::fmt;

/// The id of a generic tick request, for [`MarketDataBuilder::generic_ticks`] and
/// [`MarketDataBuilder::add_generic_tick`].
///
/// Each id asks TWS to add one or more *received* tick types to a market data stream. It is not
/// a received tick id: those are [`TickType`](crate::contracts::tick_types::TickType), a
/// different number space (`RT_VOLUME` is requested with `233` and arrives as tick `48`). The doc
/// on each constant names the received ticks it delivers. Many tick types arrive by default and
/// need no generic tick. A snapshot takes none: TWS rejects a snapshot with generic ticks with
/// error 321 (live: 2026-11-24).
///
/// The constants are the ids IB documents; an id without a constant converts from its number
/// with `From<u16>`, which the builder methods also accept directly. TWS answers an id it does
/// not accept for the contract with error 321.
///
/// # Examples
///
/// ```no_run
/// # #[cfg(feature = "sync")]
/// # fn main() -> Result<(), ibapi::Error> {
/// use ibapi::client::blocking::Client;
/// use ibapi::contracts::Contract;
/// use ibapi::market_data::realtime::GenericTick;
///
/// let client = Client::connect("127.0.0.1:4002", 100)?;
/// let contract = Contract::stock("AAPL").build();
///
/// let subscription = client
///     .market_data(&contract)
///     .generic_ticks([GenericTick::RT_VOLUME, GenericTick::SHORTABLE])
///     .subscribe()?;
/// # let _ = subscription;
/// # Ok(())
/// # }
/// # #[cfg(not(feature = "sync"))]
/// # fn main() {}
/// ```
///
/// See IB's list, column *Generic tick required*:
/// <https://www.interactivebrokers.com/docs/tws-api/doc/market-data-live/available-tick-types/introduction>
///
/// [`MarketDataBuilder::generic_ticks`]: crate::market_data::realtime::MarketDataBuilder::generic_ticks
/// [`MarketDataBuilder::add_generic_tick`]: crate::market_data::realtime::MarketDataBuilder::add_generic_tick
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GenericTick(u16);

impl GenericTick {
    /// `100` — Daily call/put option volume (currently for stocks).
    ///
    /// Delivers received ticks `OPTION_CALL_VOLUME` (29) and `OPTION_PUT_VOLUME` (30).
    pub const OPTION_VOLUME: Self = Self(100);

    /// `101` — Call/put option open interest.
    ///
    /// Delivers received ticks `OPTION_CALL_OPEN_INTEREST` (27) and
    /// `OPTION_PUT_OPEN_INTEREST` (28). On an option or a futures option, the
    /// contract's own open interest arrives on the tick for its right (27 for a
    /// call, 28 for a put), and the other tick arrives as `0`, which is not the
    /// contract's open interest. With delayed data both ticks arrive once, at
    /// subscription start, in and out of market hours; real-time data was not
    /// verified (live: 2026-11-24; `docs/wire-facts/market-data.md#open-interest-ticks`).
    /// On a stock, IB documents the aggregate call and put open interest across
    /// its options; not verified live.
    pub const OPTION_OPEN_INTEREST: Self = Self(101);

    /// `104` — 30-day historical volatility (currently for stocks).
    ///
    /// Delivers received tick `OPTION_HISTORICAL_VOL` (23).
    pub const OPTION_HISTORICAL_VOLATILITY: Self = Self(104);

    /// `105` — Average volume of the corresponding option contracts.
    ///
    /// Delivers received tick `AVG_OPT_VOLUME` (87).
    pub const AVERAGE_OPTION_VOLUME: Self = Self(105);

    /// `106` — IB's 30-day implied-volatility prediction (currently for stocks).
    ///
    /// Delivers received tick `OPTION_IMPLIED_VOL` (24).
    pub const OPTION_IMPLIED_VOLATILITY: Self = Self(106);

    /// `162` — Points the index future is over the cash index.
    ///
    /// Delivers received tick `INDEX_FUTURE_PREMIUM` (31).
    pub const INDEX_FUTURE_PREMIUM: Self = Self(162);

    /// `165` — Miscellaneous stats: weekly price ranges + 90-day average volume
    /// (stocks only).
    ///
    /// Delivers received ticks `LOW_13_WEEK` (15), `HIGH_13_WEEK` (16),
    /// `LOW_26_WEEK` (17), `HIGH_26_WEEK` (18), `LOW_52_WEEK` (19),
    /// `HIGH_52_WEEK` (20), and `AVG_VOLUME` (21).
    pub const MISC_STATS: Self = Self(165);

    /// `225` — Auction & regulatory imbalance values.
    ///
    /// Delivers received ticks `AUCTION_VOLUME` (34), `AUCTION_PRICE` (35),
    /// `AUCTION_IMBALANCE` (36), and `REGULATORY_IMBALANCE` (61).
    pub const AUCTION_VALUES: Self = Self(225);

    /// `232` — Theoretical mark price used in P&L.
    ///
    /// Delivers received tick `MARK_PRICE` (37).
    pub const MARK_PRICE: Self = Self(232);

    /// `233` — Time & Sales (last trade price/size/time, total volume, VWAP,
    /// single-trade flag), including unreportable trades.
    ///
    /// Delivers received tick `RT_VOLUME` (48).
    pub const RT_VOLUME: Self = Self(233);

    /// `236` — Shortability level + shares available to short.
    ///
    /// Delivers received ticks `SHORTABLE` (46) and `SHORTABLE_SHARES` (89).
    pub const SHORTABLE: Self = Self(236);

    /// `292` — Contract news feed.
    ///
    /// Delivers received tick `NEWS_TICK` (62).
    pub const NEWS: Self = Self(292);

    /// `293` — Trade count for the day.
    ///
    /// Delivers received tick `TRADE_COUNT` (54).
    pub const TRADE_COUNT: Self = Self(293);

    /// `294` — Trades per minute.
    ///
    /// Delivers received tick `TRADE_RATE` (55).
    pub const TRADE_RATE: Self = Self(294);

    /// `295` — Volume per minute.
    ///
    /// Delivers received tick `VOLUME_RATE` (56).
    pub const VOLUME_RATE: Self = Self(295);

    /// `318` — Last regular-trading-hours traded price.
    ///
    /// Delivers received tick `LAST_RTH_TRADE` (57).
    pub const LAST_RTH_TRADE: Self = Self(318);

    /// `375` — Time & Sales excluding unreportable trades.
    ///
    /// Delivers received tick `RT_TRD_VOLUME` (77).
    pub const RT_TRADE_VOLUME: Self = Self(375);

    /// `411` — 30-day real-time historical volatility.
    ///
    /// Delivers received tick `RT_HISTORICAL_VOL` (58).
    pub const RT_HISTORICAL_VOLATILITY: Self = Self(411);

    /// `456` — Past/future 12-month dividend sums + next dividend date/amount.
    ///
    /// Delivers received tick `IB_DIVIDENDS` (59).
    pub const IB_DIVIDENDS: Self = Self(456);

    /// `460` — Ratio of current bond principal to original principal.
    ///
    /// Delivers received tick `BOND_FACTOR_MULTIPLIER` (60).
    pub const BOND_FACTOR_MULTIPLIER: Self = Self(460);

    /// `577` — Last price of ETF's Net Asset Value.
    ///
    /// Delivers received tick `ETF_NAV_LAST` (96).
    pub const ETF_NAV_LAST: Self = Self(577);

    /// `586` — IPO pricing data.
    ///
    /// Delivers received ticks `ESTIMATED_IPO_MIDPOINT` (101) and
    /// `FINAL_IPO_LAST` (102).
    pub const IPO_PRICES: Self = Self(586);

    /// `588` — Total outstanding futures contracts.
    ///
    /// Delivers received tick `FUTURES_OPEN_INTEREST` (86) on a future. Delayed
    /// data carries it as the subscription starts; no tick 86 arrived on a
    /// futures option (live: 2026-11-24). For an option's open interest use
    /// [`OPTION_OPEN_INTEREST`](Self::OPTION_OPEN_INTEREST).
    pub const FUTURES_OPEN_INTEREST: Self = Self(588);

    /// `595` — Past 3/5/10-minute volume (stocks only).
    ///
    /// Delivers received ticks `SHORT_TERM_VOLUME_3_MIN` (63),
    /// `SHORT_TERM_VOLUME_5_MIN` (64), and `SHORT_TERM_VOLUME_10_MIN` (65).
    pub const SHORT_TERM_VOLUME: Self = Self(595);

    /// `614` — High/Low NAV prices for the day.
    ///
    /// Delivers received ticks `ETF_NAV_HIGH` (98) and `ETF_NAV_LOW` (99).
    pub const ETF_NAV_HIGH_LOW: Self = Self(614);

    /// `619` — Slower mark-price update used in system calculations.
    ///
    /// Delivers received tick `CREDITMAN_SLOW_MARK_PRICE` (79).
    pub const CREDITMAN_SLOW_MARK_PRICE: Self = Self(619);

    /// `623` — Last price of ETF's NAV for frozen data.
    ///
    /// Delivers received tick `ETF_FROZEN_NAV_LAST` (97).
    pub const ETF_FROZEN_NAV_LAST: Self = Self(623);

    /// `760` — Implied bid/ask prices for combo (BAG) contracts.
    ///
    /// Delivers received ticks `COMBO_IMPLIED_BID` (112) and `COMBO_IMPLIED_ASK` (113).
    ///
    /// Requires TWS/Gateway server version 227 (`COMBO_IMPLIED_BID_ASK`) or later. Server 226
    /// rejects it with error 321 ("Incorrect generic tick list"), on a BAG and a stock alike
    /// (live: 2026-12-01; `docs/wire-facts/market-data.md`).
    pub const COMBO_IMPLIED_BID_ASK: Self = Self(760);

    /// `787` — Odd-lot bid/ask quotes.
    ///
    /// Delivers received ticks `ODD_LOT_BID` (105), `ODD_LOT_ASK` (106),
    /// `ODD_LOT_BID_SIZE` (107), `ODD_LOT_ASK_SIZE` (108), `ODD_LOT_BID_EXCH` (109),
    /// and `ODD_LOT_ASK_EXCH` (110).
    ///
    /// Requires TWS/Gateway server version 225 (`ODD_LOT_BID_ASK_QUOTES`) or later.
    pub const ODD_LOT: Self = Self(787);

    /// The id as a number, as it is sent to TWS.
    ///
    /// # Examples
    ///
    /// ```
    /// use ibapi::market_data::realtime::GenericTick;
    ///
    /// assert_eq!(GenericTick::RT_VOLUME.id(), 233);
    /// assert_eq!(GenericTick::from(236).id(), 236);
    /// ```
    pub const fn id(self) -> u16 {
        self.0
    }
}

// Keep `u16` the only integer conversion: a second one (`From<i32>`, ...) would make every
// integer-literal call (`.generic_ticks([233, 236])`, `.add_generic_tick(258)`) ambiguous.
impl From<u16> for GenericTick {
    fn from(id: u16) -> Self {
        Self(id)
    }
}

impl From<&u16> for GenericTick {
    fn from(id: &u16) -> Self {
        Self(*id)
    }
}

impl From<&GenericTick> for GenericTick {
    fn from(tick: &GenericTick) -> Self {
        *tick
    }
}

impl fmt::Display for GenericTick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
#[path = "generic_tick_tests.rs"]
mod tests;
