//! The account-updates frames TWS last sent on the current stream, so a
//! second subscription to the account can start from them.
//!
//! TWS answers a repeated `reqAccountUpdates` for the subscribed account with
//! nothing (`docs/wire-facts/accounts.md`), so a second `account_updates`
//! caller sends no request. It is handed the latest frame of each account
//! value and position seen so far, in the order the items first arrived, then
//! the latest `AccountUpdateTime`, then the dump's `AccountDownloadEnd` if
//! that has arrived, then live updates like every other subscription. The
//! copy holds one frame per item, so the dump's interleaved
//! `AccountUpdateTime` frames collapse into the one before the end marker.

use std::collections::HashMap;

use crate::messages::{IncomingMessages, ResponseMessage};

/// What identifies a frame that a later frame replaces.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Key {
    /// An `AccountValue`: TWS sends no duplicate key and currency pair on
    /// `reqAccountUpdates` (`docs/wire-facts/accounts.md`).
    Value {
        account: Option<String>,
        key: Option<String>,
        currency: Option<String>,
    },
    /// A `PortfolioValue`, by contract id.
    Position { account: Option<String>, con_id: Option<i32> },
}

/// The latest frames of the live account-updates stream; empty while no
/// account's updates are live.
#[derive(Debug, Default)]
pub(crate) struct AccountSnapshot {
    /// Set while a stream is live: frames that arrive after its last
    /// subscription is gone are not recorded.
    live: bool,
    /// The latest frame per key, in the order each key first arrived.
    frames: Vec<ResponseMessage>,
    index: HashMap<Key, usize>,
    /// The latest `AccountUpdateTime`.
    time: Option<ResponseMessage>,
    /// The initial dump's end marker, once it has arrived.
    end: Option<ResponseMessage>,
}

impl AccountSnapshot {
    /// Starts recording a new stream, forgetting any earlier one.
    pub(crate) fn start(&mut self) {
        *self = Self {
            live: true,
            ..Self::default()
        };
    }

    /// Stops recording and forgets the stream: its last subscription is gone,
    /// or the session ended.
    pub(crate) fn stop(&mut self) {
        *self = Self::default();
    }

    /// Records `message`, a frame of the account-updates stream.
    pub(crate) fn record(&mut self, message_type: IncomingMessages, message: &ResponseMessage) {
        if !self.live {
            return;
        }
        let slot = match message_type {
            IncomingMessages::AccountDownloadEnd => &mut self.end,
            IncomingMessages::AccountUpdateTime => &mut self.time,
            _ => {
                if let Some(key) = key_of(message_type, message) {
                    self.replace(key, message);
                }
                return;
            }
        };
        *slot = Some(message.clone());
    }

    /// Replaces the frame recorded under `key`, or appends `message` as a new
    /// item.
    fn replace(&mut self, key: Key, message: &ResponseMessage) {
        match self.index.get(&key) {
            Some(&at) => self.frames[at] = message.clone(),
            None => {
                self.index.insert(key, self.frames.len());
                self.frames.push(message.clone());
            }
        }
    }

    /// The frames a new subscription to the live account starts from: the
    /// latest of each value and position, the latest update time, then the
    /// end marker once the initial dump has ended.
    pub(crate) fn seed(&self) -> Vec<ResponseMessage> {
        self.frames.iter().chain(&self.time).chain(&self.end).cloned().collect()
    }
}

/// The key a later frame of the same item replaces; `None` for a frame that
/// is not recorded (not an account-updates item, or undecodable).
fn key_of(message_type: IncomingMessages, message: &ResponseMessage) -> Option<Key> {
    match message_type {
        IncomingMessages::AccountValue => {
            let value = message.proto::<crate::proto::AccountValue>().ok()?;
            Some(Key::Value {
                account: value.account_name,
                key: value.key,
                currency: value.currency,
            })
        }
        IncomingMessages::PortfolioValue => {
            let position = message.proto::<crate::proto::PortfolioValue>().ok()?;
            Some(Key::Position {
                account: position.account_name,
                con_id: position.contract.and_then(|contract| contract.con_id),
            })
        }
        _ => None,
    }
}

#[cfg(test)]
#[path = "account_snapshot_tests.rs"]
mod tests;
