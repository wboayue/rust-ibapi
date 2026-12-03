//! One-shot TWS-style handshake listener for `AsyncConnection::connect*` and
//! `Client::connect*` (async) tests. Mirrors `transport/sync/test_listener.rs`.

use std::net::SocketAddr;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use crate::messages::encode_raw_length;

pub(crate) async fn spawn_handshake_listener(frames: Vec<Vec<u8>>) -> (SocketAddr, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind 127.0.0.1:0");
    let addr = listener.local_addr().expect("local_addr");
    let handle = tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            serve_handshake(stream, frames).await;
        }
    });
    (addr, handle)
}

/// Read the client's handshake request on `stream`, replay `frames`
/// length-prefixed, then drain further writes until the client closes.
pub(crate) async fn serve_handshake<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S, frames: Vec<Vec<u8>>) {
    if read_handshake_request(&mut stream).await.is_err() {
        return;
    }
    for frame in &frames {
        let packet = encode_raw_length(frame);
        if stream.write_all(&packet).await.is_err() {
            return;
        }
    }
    let _ = stream.flush().await;

    // Drain further writes (start_api + later traffic) until the client
    // closes the stream.
    let mut sink = [0u8; 1024];
    while stream.read(&mut sink).await.map(|n| n > 0).unwrap_or(false) {}
}

/// The magic token "API\0" (4 bytes, no length prefix), then the
/// length-prefixed version range.
async fn read_handshake_request<S: AsyncRead + Unpin>(stream: &mut S) -> std::io::Result<()> {
    let mut magic = [0u8; 4];
    stream.read_exact(&mut magic).await?;
    let mut len_bytes = [0u8; 4];
    stream.read_exact(&mut len_bytes).await?;
    let mut version_range = vec![0u8; u32::from_be_bytes(len_bytes) as usize];
    stream.read_exact(&mut version_range).await.map(drop)
}
