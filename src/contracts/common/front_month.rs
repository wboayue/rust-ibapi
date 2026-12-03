//! Shared steps of `Client::front_month`: TWS answers `contract_details` on a continuous future
//! with one row, IB's current front contract, still typed `CONTFUT`; a lookup by that row's
//! contract id returns the same contract as a `FUT` (live: 2026-12-02,
//! `docs/wire-facts/contracts.md#front-month-futures-ask-tws-not-the-calendar`).

use crate::contracts::{Contract, ContractDetails, SecurityType};
use crate::Error;

/// Rejects anything but a continuous future, before a request is sent.
pub(in crate::contracts) fn check_continuous_future(contract: &Contract) -> Result<(), Error> {
    if contract.security_type == Some(SecurityType::ContinuousFuture) {
        Ok(())
    } else {
        Err(Error::InvalidArgument(format!(
            "front_month takes a continuous future (Contract::continuous_futures), got security type {:?}",
            contract.security_type
        )))
    }
}

/// The one row TWS answers with; any other count is unexpected.
pub(in crate::contracts) fn single_row(rows: Vec<ContractDetails>, lookup: &str) -> Result<ContractDetails, Error> {
    let count = rows.len();
    let mut rows = rows.into_iter();
    match (rows.next(), count) {
        (Some(row), 1) => Ok(row),
        _ => Err(Error::UnexpectedResponse(format!("{lookup}: expected 1 contract, TWS sent {count}"))),
    }
}

/// The query that turns the continuous future's row into the `FUT`: its contract id and exchange.
pub(in crate::contracts) fn by_id_query(row: &ContractDetails) -> Contract {
    Contract {
        contract_id: row.contract.contract_id,
        exchange: row.contract.exchange.clone(),
        ..Default::default()
    }
}

#[cfg(test)]
#[path = "front_month_tests.rs"]
mod tests;
