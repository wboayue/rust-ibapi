//! Connection-status monitor using `Client::notice_stream()`.
//!
//! Subscribes to globally routed IB notices — codes that arrive without a
//! `request_id` — and prints a categorized line for each one. Typical traffic
//! includes connectivity changes (1100/1101/1102) and farm-status updates
//! (2104/2105/2106/2107/2108), plus the client's own events: a gap in the
//! stream (lag, reconnect) and frames it could not deliver.
//!
//! ```bash
//! cargo run --no-default-features --features sync --example notice_stream
//! ```

use ibapi::client::blocking::Client;
use ibapi::notices::{DroppedFrame, NoticeEvent};
use ibapi::subscriptions::Gap;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    env_logger::init();

    let client = Client::connect("127.0.0.1:4002", 100)?;
    println!("connected; server version {}", client.server_version());

    let stream = client.notice_stream();
    println!("listening for global notices (Ctrl+C to exit)...");

    for event in stream.iter() {
        match event {
            NoticeEvent::Notice(notice) if notice.is_system_message() => println!("[system]       {notice}"),
            NoticeEvent::Notice(notice) if notice.is_informational() => println!("[info]         {notice}"),
            NoticeEvent::Notice(notice) => eprintln!("[error]        {notice}"),
            NoticeEvent::Gap(gap @ Gap::Lagged { .. }) => eprintln!("[lagged]       {gap}; connection state unknown"),
            NoticeEvent::Gap(gap @ Gap::Reconnected) => println!("[reconnected]  {gap}"),
            // `Gap` is non-exhaustive. `LiveUpdatesLost` comes only from `Client::resubscribing`.
            NoticeEvent::Gap(gap) => println!("[gap]          {gap}"),
            NoticeEvent::DroppedFrame(frame @ DroppedFrame::UnknownType { .. }) => eprintln!("[desync?]      {frame}"),
            NoticeEvent::DroppedFrame(frame) => eprintln!("[dropped]      {frame}"),
        }
    }
    Ok(())
}
