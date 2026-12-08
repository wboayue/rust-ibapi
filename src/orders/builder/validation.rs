use super::types::BracketPrices;
use crate::builder::ValidationError;
use crate::orders::Action;

/// Validates bracket order prices
pub(crate) fn validate_bracket_prices(action: &Action, prices: &BracketPrices) -> Result<(), ValidationError> {
    let BracketPrices {
        entry,
        take_profit,
        stop_loss,
    } = *prices;

    match action {
        Action::Buy => {
            if take_profit <= entry {
                return Err(ValidationError::InvalidBracketOrder(format!(
                    "Take profit ({}) must be above entry ({}) for buy orders",
                    take_profit, entry
                )));
            }
            if stop_loss >= entry {
                return Err(ValidationError::InvalidBracketOrder(format!(
                    "Stop loss ({}) must be below entry ({}) for buy orders",
                    stop_loss, entry
                )));
            }
        }
        Action::Sell | Action::SellShort | Action::SellLong => {
            if take_profit >= entry {
                return Err(ValidationError::InvalidBracketOrder(format!(
                    "Take profit ({}) must be below entry ({}) for sell orders",
                    take_profit, entry
                )));
            }
            if stop_loss <= entry {
                return Err(ValidationError::InvalidBracketOrder(format!(
                    "Stop loss ({}) must be above entry ({}) for sell orders",
                    stop_loss, entry
                )));
            }
        }
    }

    Ok(())
}

/// Validates stop price relative to current market price
#[cfg(test)]
pub fn validate_stop_price(action: &Action, stop_price: f64, current_price: Option<f64>) -> Result<(), ValidationError> {
    if let Some(current) = current_price {
        match action {
            Action::Buy if stop_price <= current => return Err(ValidationError::InvalidStopPrice { stop: stop_price, current }),
            Action::Sell | Action::SellShort if stop_price >= current => return Err(ValidationError::InvalidStopPrice { stop: stop_price, current }),
            _ => {}
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "validation_tests.rs"]
mod tests;
