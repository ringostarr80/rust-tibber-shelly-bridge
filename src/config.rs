use std::env::{self, VarError};
use std::error::Error;
use std::fmt;

use crate::tibber::types::PriceResolution;

#[derive(Debug)]
pub enum ConfigError {
    Missing(&'static str),
    Invalid { name: &'static str, reason: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Missing(name) => write!(f, "{name} environment variable must be set"),
            ConfigError::Invalid { name, reason } => {
                write!(f, "{name} environment variable is invalid: {reason}")
            }
        }
    }
}

impl Error for ConfigError {}

pub struct Config {
    pub tibber_access_token: String,
    pub tibber_api_url: String,
    pub tibber_price_resolution: PriceResolution,
    pub shelly_api_token: String,
    pub shelly_api_url: String,
    pub max_retries: u8,
    pub retry_delay_seconds: u8,
}

impl Config {
    pub fn load() -> Result<Self, ConfigError> {
        let _ = dotenvy::dotenv();

        Self::from_vars(|name| env::var(name))
    }

    fn from_vars(var: impl Fn(&str) -> Result<String, VarError>) -> Result<Self, ConfigError> {
        let optional = |name| match var(name) {
            Ok(value) => Ok(Some(value).filter(|value| !value.is_empty())),
            Err(VarError::NotPresent) => Ok(None),
            // Drop the original error, it contains the value and thereby possibly a token
            Err(VarError::NotUnicode(_)) => Err(ConfigError::Invalid {
                name,
                reason: "contains invalid characters".to_string(),
            }),
        };
        let required = |name| optional(name)?.ok_or(ConfigError::Missing(name));
        let number = |name, default| match optional(name)? {
            Some(value) => value.parse::<u8>().map_err(|_| ConfigError::Invalid {
                name,
                reason: format!("expected a number from {} to {}", u8::MIN, u8::MAX),
            }),
            None => Ok(default),
        };

        // Required: Tibber Access Token
        let tibber_access_token = required("TIBBER_ACCESS_TOKEN")?;

        // Optional: Tibber API URL (default: official API endpoint)
        let tibber_api_url = optional("TIBBER_API_URL")?
            .unwrap_or_else(|| "https://api.tibber.com/v1-beta/gql".to_string());

        // Optional: Tibber Price Resolution (default: hourly prices)
        let tibber_price_resolution = match optional("TIBBER_PRICE_RESOLUTION")? {
            Some(value) => {
                value
                    .parse::<PriceResolution>()
                    // Drop the original error, it contains the value and thereby possibly a token
                    .map_err(|_| ConfigError::Invalid {
                        name: "TIBBER_PRICE_RESOLUTION",
                        reason: "expected HOURLY or QUARTER_HOURLY".to_string(),
                    })?
            }
            None => PriceResolution::default(),
        };

        // Required: Shelly API Token
        let shelly_api_token = required("SHELLY_API_TOKEN")?;

        // Required: Shelly API URL
        let shelly_api_url = required("SHELLY_API_URL")?;

        // Optional: Max Retries (default: 3)
        let max_retries = number("MAX_RETRIES", 3)?;

        // Optional: Retry Delay (default: 5)
        let retry_delay_seconds = number("RETRY_DELAY_SECONDS", 5)?;

        Ok(Self {
            tibber_access_token,
            tibber_api_url,
            tibber_price_resolution,
            shelly_api_token,
            shelly_api_url,
            max_retries,
            retry_delay_seconds,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const REQUIRED: [(&str, &str); 3] = [
        ("TIBBER_ACCESS_TOKEN", "tibber-token"),
        ("SHELLY_API_TOKEN", "shelly-token"),
        ("SHELLY_API_URL", "https://shelly.example"),
    ];

    fn load(vars: &HashMap<&str, &str>) -> Result<Config, String> {
        Config::from_vars(|name| {
            let value = vars.get(name).ok_or(VarError::NotPresent)?;
            Ok(value.to_string())
        })
        .map_err(|error| error.to_string())
    }

    /// Loads the required variables, replaced and completed by `vars`
    fn load_with(vars: &[(&str, &str)]) -> Result<Config, String> {
        load(&REQUIRED.iter().chain(vars).copied().collect())
    }

    #[test]
    fn reads_every_variable() {
        let config = load_with(&[
            ("TIBBER_API_URL", "https://tibber.example"),
            ("TIBBER_PRICE_RESOLUTION", "QUARTER_HOURLY"),
            ("MAX_RETRIES", "0"),
            ("RETRY_DELAY_SECONDS", "255"),
        ])
        .ok()
        .unwrap();

        assert_eq!(config.tibber_access_token, "tibber-token");
        assert_eq!(config.tibber_api_url, "https://tibber.example");
        assert_eq!(
            config.tibber_price_resolution,
            PriceResolution::QuarterHourly
        );
        assert_eq!(config.shelly_api_token, "shelly-token");
        assert_eq!(config.shelly_api_url, "https://shelly.example");
        assert_eq!(config.max_retries, 0);
        assert_eq!(config.retry_delay_seconds, 255);
    }

    #[test]
    fn uses_defaults_for_missing_and_empty_variables() {
        let empty = [
            ("TIBBER_API_URL", ""),
            ("TIBBER_PRICE_RESOLUTION", ""),
            ("MAX_RETRIES", ""),
            ("RETRY_DELAY_SECONDS", ""),
        ];

        for vars in [&[][..], &empty] {
            let config = load_with(vars).ok().unwrap();

            assert_eq!(config.tibber_api_url, "https://api.tibber.com/v1-beta/gql");
            assert_eq!(config.tibber_price_resolution, PriceResolution::Hourly);
            assert_eq!(config.max_retries, 3);
            assert_eq!(config.retry_delay_seconds, 5);
        }
    }

    #[test]
    fn rejects_missing_required_variable() {
        for (name, _) in REQUIRED {
            let mut vars = HashMap::from(REQUIRED);
            vars.remove(name);

            assert_eq!(
                load(&vars).err(),
                Some(format!("{name} environment variable must be set"))
            );
        }
    }

    #[test]
    fn rejects_empty_required_variable() {
        for (name, _) in REQUIRED {
            assert_eq!(
                load_with(&[(name, "")]).err(),
                Some(format!("{name} environment variable must be set"))
            );
        }
    }

    #[test]
    fn rejects_invalid_number() {
        for name in ["MAX_RETRIES", "RETRY_DELAY_SECONDS"] {
            for value in ["abc", "-1", "256", "1.5"] {
                assert_eq!(
                    load_with(&[(name, value)]).err(),
                    Some(format!(
                        "{name} environment variable is invalid: expected a number from 0 to 255"
                    ))
                );
            }
        }
    }

    #[test]
    fn rejects_unknown_price_resolution() {
        // A misplaced quote in the .env file can pull the next line into the value
        for value in ["DAILY", "HOURLY\nSHELLY_API_TOKEN=secret"] {
            assert_eq!(
                load_with(&[("TIBBER_PRICE_RESOLUTION", value)]).err(),
                Some(
                    "TIBBER_PRICE_RESOLUTION environment variable is invalid: \
                     expected HOURLY or QUARTER_HOURLY"
                        .to_string()
                )
            );
        }
    }

    #[test]
    fn does_not_reveal_value_with_invalid_characters() {
        let error = Config::from_vars(|_| Err(VarError::NotUnicode("secret".into())))
            .err()
            .unwrap();

        assert_eq!(
            error.to_string(),
            "TIBBER_ACCESS_TOKEN environment variable is invalid: contains invalid characters"
        );
        assert!(!format!("{error:?}").contains("secret"));
    }
}
