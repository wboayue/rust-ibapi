pub(super) mod decoders;

use crate::contracts::SecurityType;

/// The series TWS serves trade prices from for a security type, shared by the historical and
/// realtime `WhatToShow::trades_for`. Each maps it to its own enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TradeSeries {
    /// `AGGTRADES`: crypto.
    Aggregated,
    /// `TRADES`.
    Trades,
}

/// `None` where TWS has no trade data for the type, or the type is not recognized.
///
/// Exhaustive on purpose: a new `SecurityType` variant must be placed here, not fall into a
/// default. Live-checked rows:
/// `docs/wire-facts/market-data.md#trade-price-whattoshow-by-security-type`.
pub(super) fn trade_series(security_type: &SecurityType) -> Option<TradeSeries> {
    match security_type {
        SecurityType::Crypto => Some(TradeSeries::Aggregated),
        // Probed: historical TRADES draws 162, realtime TRADES 420 (CFD realtime not probed).
        SecurityType::ForexPair | SecurityType::Commodity | SecurityType::CFD => None,
        // News carries headlines, not prices; an unrecognized type has no row to apply.
        SecurityType::News | SecurityType::Unknown(_) => None,
        // Probed.
        SecurityType::Stock | SecurityType::Option | SecurityType::Future | SecurityType::FuturesOption | SecurityType::Index => {
            Some(TradeSeries::Trades)
        }
        // Not probed: TRADES is the default for an exchange-traded instrument.
        SecurityType::ContinuousFuture
        | SecurityType::Spread
        | SecurityType::Warrant
        | SecurityType::Bond
        | SecurityType::MutualFund
        | SecurityType::StructuredProduct
        | SecurityType::EventContract => Some(TradeSeries::Trades),
    }
}
