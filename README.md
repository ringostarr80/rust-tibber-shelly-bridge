[![Quality Gate Status](https://sonarcloud.io/api/project_badges/measure?project=ringostarr80_rust-tibber-shelly-bridge&metric=alert_status)](https://sonarcloud.io/summary/new_code?id=ringostarr80_rust-tibber-shelly-bridge)
[![Rust](https://github.com/ringostarr80/rust-tibber-shelly-bridge/actions/workflows/rust.yml/badge.svg)](https://github.com/ringostarr80/rust-tibber-shelly-bridge/actions/workflows/rust.yml)

# rust-tibber-shelly-bridge

## What does it do?

This tool connects to the Tibber API, fetches the current electricity price for your home, and then sends it to the Shelly Cloud API. Handy if you want to control your Shelly devices based on current electricity prices!

## Features

- 🔄 Automatic retry logic for connection issues
- 📝 Proper logging
- ⚙️ Configurable via environment variables
- 🚀 Single-threaded async runtime for minimal overhead
- 🛡️ Clean error handling

## Installation

### Prerequisites

- Rust (best installed via [rustup](https://rustup.rs/))
- A Tibber account with API token
- Access to the Shelly Cloud API

### Build

```bash
git clone https://github.com/ringostarr80/rust-tibber-shelly-bridge.git
cd rust-tibber-shelly-bridge
cargo build --release
```

The binary will be located at `target/release/rust-tibber-shelly-bridge`.

## Configuration

The tool uses environment variables for configuration. The easiest way is to copy the `.env_sample` file to `.env` and edit it to your needs.

The tool reads `.env` only from the directory you start it in. If there is no such file or no access to this directory, it runs without the file and logs that. It also logs a warning if it ignores a `.env` file in a parent directory or a directory named `.env`. Variables set in the environment take precedence over the file. If the file cannot be read, is faulty or sets a variable more than once, the tool exits, even if the environment contains all required variables.

### Environment Variables in Detail

| Variable              | Required | Default | Description |
|-----------------------|----------|---------|-------------|
| `TIBBER_ACCESS_TOKEN` | ✅       | -       | Your Tibber API token |
| `TIBBER_API_URL`      | ❌        | `https://api.tibber.com/v1-beta/gql` | Tibber GraphQL endpoint |
| `TIBBER_PRICE_RESOLUTION` | ❌    | `HOURLY` | `HOURLY` or `QUARTER_HOURLY`, see below |
| `SHELLY_API_TOKEN`    | ✅       | -       | Your Shelly API token |
| `SHELLY_API_URL`      | ✅       | -       | Shelly API endpoint |
| `MAX_RETRIES`         | ❌        | `3`     | Number of retry attempts (0 to 255) |
| `RETRY_DELAY_SECONDS` | ❌        | `5`     | Wait time between retries (0 to 255) |

A variable that is empty or contains only whitespace counts as not set. Whitespace at the start or end of a value is ignored. Tokens and URLs must not contain any other whitespace. Both URLs must start with `https://` because the tool sends your tokens to them. They must point directly to the API because the tool does not follow redirects. If the configuration is incomplete or invalid, the tool logs the problem and exits before it sends a request.

### Quarter-Hourly Prices

Set `TIBBER_PRICE_RESOLUTION` to `QUARTER_HOURLY` if Tibber bills you per quarter hour. The tool sends the price once per run, so run it at least every 15 minutes. Otherwise Shelly keeps using an outdated price.

## Usage

```bash
# With .env file
cargo run

# With custom log level
RUST_LOG=debug cargo run
```

## Example Output

```
[2025-12-23T21:27:32Z INFO  rust_tibber_shelly_bridge] Current price from Tibber: 0.2866 EUR
[2025-12-23T21:27:32Z INFO  rust_tibber_shelly_bridge] Price successfully sent to Shelly
```
