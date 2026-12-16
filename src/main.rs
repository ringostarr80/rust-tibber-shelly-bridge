mod config;
mod error;
mod http;
mod retry;
mod shelly;
mod tibber;

use config::Config;
use error::with_causes;
use retry::retry_with_backoff;
use shelly::client::ShellyClient;
use std::error::Error;
use std::process::ExitCode;
use tibber::client::TibberClient;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{}", with_causes(error.as_ref()));
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::load()?;

    let tibber_client = TibberClient::new(
        config.tibber_access_token,
        config.tibber_api_url,
        config.tibber_price_resolution,
    );
    let (price, currency) = retry_with_backoff(
        || tibber_client.get_current_price(),
        config.max_retries,
        config.retry_delay_seconds,
    )
    .await?;

    log::info!("Current price from Tibber: {} {}", price, currency);

    let shelly_client = ShellyClient::new(config.shelly_api_token, config.shelly_api_url);
    retry_with_backoff(
        || shelly_client.send_price(price),
        config.max_retries,
        config.retry_delay_seconds,
    )
    .await?;

    log::info!("Price successfully sent to Shelly");

    Ok(())
}
