# Feature Flags

`ibapi` ships with the asynchronous client enabled by default. The optional `sync` feature adds the blocking client and can be enabled on its own (after disabling defaults) or alongside the async client.

## Configurations at a Glance

| Mode | Command | Primary client path | Blocking client path |
|------|---------|---------------------|----------------------|
| Default async | `cargo build` | `client::Client` | – |
| Sync only | `cargo build --no-default-features --features sync` | `client::Client` | `client::blocking::Client` (alias of `client::Client`) |
| Async + sync | `cargo build --all-features` (or `--no-default-features --features "sync async"`) | `client::Client` (async) | `client::blocking::Client` |

## Available Features

- **`async`** (default): Tokio-based, non-blocking client and supporting types.
- **`sync`**: Threaded client using crossbeam channels, plus blocking subscription helpers.
- **`utoipa-6`**: Derives `utoipa::ToSchema` (utoipa 6) on public data types for OpenAPI schema generation. Named for the utoipa major it targets; a later major gets its own `utoipa-<major>` feature, and if several are enabled the newest wins. Combines with either client. (`utoipa` itself is an internal switch; enabling it alone fails to compile.)

## Feature Guard Patterns

Use explicit guards so intent stays clear in each configuration:

```rust
#[cfg(feature = "sync")]
use std::thread;

#[cfg(feature = "async")]
use tokio::task;

// Code that should only compile when sync is enabled without async
#[cfg(all(feature = "sync", not(feature = "async")))]
fn sync_only_behavior() {}
```

The crate enforces that at least one of the two features is enabled; both may be active simultaneously.

## Usage in Cargo.toml

```toml
[dependencies]
# Default async client
ibapi = "6.2"

# Sync-only (disable defaults)
ibapi = { version = "6.2", default-features = false, features = ["sync"] }

# Async + blocking together
ibapi = { version = "6.2", default-features = false, features = ["sync", "async"] }
```

## Testing with Features

Always exercise the configurations your change touches:

```bash
# Default async build
cargo test

# Sync-only build
cargo test --no-default-features --features sync

# Combined build
cargo test --all-features
```

Apply the same pattern to `cargo clippy` and other verification commands.

## WASI

The async client builds for `wasm32-wasip2`. tokio's `net` and `rt-multi-thread` are unavailable there, so `Cargo.toml` enables them only off wasm, and the client has no built-in TCP socket: open the stream with `ClientBuilder::connector` and run on a current-thread runtime. `examples/wasi` is a standalone crate that does this with tokio's `TcpStream` under `--cfg tokio_unstable`; CI's `wasm32-wasip2` job builds it.

```bash
cargo clippy --lib --target wasm32-wasip2 --no-default-features --features async -- -D warnings
```

## Key Differences

### Sync Mode
- Uses `std::thread` for concurrency
- Crossbeam channels for communication
- Blocking I/O operations
- Returns `Result<T, Error>`
- Subscriptions implement `IntoIterator` (by value and by reference) and offer `iter()`, `iter_data()` and `next()`

### Async Mode
- Uses the `tokio` runtime
- `tokio::sync` primitives
- Non-blocking I/O with `.await`
- Returns `Result<T, Error>` (with `.await`)
- Subscriptions implement `Stream`
