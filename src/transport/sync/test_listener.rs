//! One-shot TWS-style handshake listener for `Client::connect*` tests.
//!
//! Bound to `127.0.0.1:0` (kernel-assigned port). Accepts a single connection,
//! consumes the client's `API\0` + version range + `start_api` writes, replays
//! the supplied frames length-prefixed, then drains further writes until the
//! client closes the stream so the dispatcher's read-timeout loop sees a clean
//! shutdown when `Client` drops.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::thread::{self, JoinHandle};

use crate::messages::encode_raw_length;

/// How the listener turns away a connection before the one it serves.
#[derive(Clone, Copy, Debug)]
pub(crate) enum TurnAway {
    /// Close it with the handshake request unread, so the client meets a reset,
    /// as after notice 10141 from a restarting TWS.
    Reset,
    /// Read the handshake request, then close it, so the client meets end of file.
    Close,
    /// Answer the handshake, send notice 10141 as a restarting paper TWS does,
    /// then wait for the client to close.
    Disclaimer,
}

pub(crate) fn spawn_handshake_listener(frames: Vec<Vec<u8>>) -> (SocketAddr, JoinHandle<()>) {
    spawn_handshake_listener_after(&[], frames)
}

/// [`spawn_handshake_listener`] that first turns away one connection per
/// entry of `turned_away`.
pub(crate) fn spawn_handshake_listener_after(turned_away: &[TurnAway], frames: Vec<Vec<u8>>) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
    let addr = listener.local_addr().expect("local_addr");
    let turned_away = turned_away.to_vec();
    let handle = thread::spawn(move || {
        for how in turned_away {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            match how {
                // Waits for the request to arrive, leaving it unread.
                TurnAway::Reset => drop(stream.peek(&mut [0u8; 1])),
                TurnAway::Close => drop(read_handshake_request(&mut stream)),
                TurnAway::Disclaimer => {
                    if read_handshake_request(&mut stream).is_ok() {
                        for frame in [&frames[0], &disclaimer_frame()] {
                            let _ = stream.write_all(&encode_raw_length(frame));
                        }
                        // Closing now could reset the socket before the client
                        // reads the notice.
                        let _ = std::io::copy(&mut stream, &mut std::io::sink());
                    }
                }
            }
        }
        let (mut stream, _) = match listener.accept() {
            Ok(s) => s,
            Err(_) => return,
        };

        if read_handshake_request(&mut stream).is_err() {
            return;
        }

        // Replay scripted handshake response + post-handshake frames.
        for frame in &frames {
            let packet = encode_raw_length(frame);
            if stream.write_all(&packet).is_err() {
                return;
            }
        }

        // Drain further writes (start_api + any later traffic) until the
        // client closes. read returning 0 bytes signals the client's drop.
        let mut sink = [0u8; 1024];
        while stream.read(&mut sink).map(|n| n > 0).unwrap_or(false) {}
    });
    (addr, handle)
}

/// Notice 10141 as a restarting paper TWS sent it during the handshake.
pub(crate) fn disclaimer_frame() -> Vec<u8> {
    crate::common::test_utils::helpers::error_frame(-1, 10141, "Paper trading disclaimer must first be accepted for API connection.")
}

/// The magic token "API\0" (4 bytes, no length prefix), then the
/// length-prefixed version range.
fn read_handshake_request(stream: &mut TcpStream) -> std::io::Result<()> {
    let mut magic = [0u8; 4];
    stream.read_exact(&mut magic)?;
    read_length_prefixed(stream).map(drop)
}

fn read_length_prefixed(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
    let mut len_bytes = [0u8; 4];
    stream.read_exact(&mut len_bytes)?;
    let len = u32::from_be_bytes(len_bytes) as usize;
    let mut data = vec![0u8; len];
    stream.read_exact(&mut data)?;
    Ok(data)
}
