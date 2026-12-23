use std::collections::HashMap;
use std::env::{self, VarError};
use std::error::Error;
use std::fmt;
use std::fs::{self, File, Metadata};
use std::io::{self, Read};
use std::path::PathBuf;

use reqwest::Url;

use crate::tibber::types::PriceResolution;

#[derive(Debug)]
pub enum ConfigError {
    DotenvUnreadable(io::Error),
    DotenvInvalid,
    DotenvRepeated(String),
    Missing(&'static str),
    Invalid { name: &'static str, reason: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::DotenvUnreadable(_) => write!(f, ".env file cannot be read"),
            ConfigError::DotenvInvalid => write!(
                f,
                ".env file is invalid: a line cannot be parsed (not shown, it may contain a token)"
            ),
            ConfigError::DotenvRepeated(name) => {
                write!(f, ".env file is invalid: {name} is set more than once")
            }
            ConfigError::Missing(name) => write!(f, "{name} environment variable must be set"),
            ConfigError::Invalid { name, reason } => {
                write!(f, "{name} environment variable is invalid: {reason}")
            }
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            ConfigError::DotenvUnreadable(err) => Some(err),
            _ => None,
        }
    }
}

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
        let content = read_dotenv(open_dotenv(".env"))?.unwrap_or_else(|| {
            if let Some(path) = find_dotenv_in_parents() {
                log::warn!(
                    "Ignoring {}: only a .env file in the start directory is read",
                    path.display()
                );
            }
            log::info!("No .env file read, using only environment variables and defaults");
            String::new()
        });
        let dotenv = parse_dotenv(&content)?;
        // Before dotenvy changes the environment, it replaces variables with invalid characters
        let config = Self::from_sources(|name| env::var(name), &dotenv)?;
        // Libraries read variables on their own, e.g. HTTPS_PROXY
        dotenvy::from_read(content.as_bytes()).map_err(|_| ConfigError::DotenvInvalid)?;

        Ok(config)
    }

    fn from_sources(
        var: impl Fn(&str) -> Result<String, VarError>,
        dotenv: &HashMap<String, String>,
    ) -> Result<Self, ConfigError> {
        Self::from_vars(|name| match var(name) {
            Ok(value) if !value.trim().is_empty() => Ok(value),
            Err(error @ VarError::NotUnicode(_)) => Err(error),
            _ => dotenv.get(name).cloned().ok_or(VarError::NotPresent),
        })
    }

    fn from_vars(var: impl Fn(&str) -> Result<String, VarError>) -> Result<Self, ConfigError> {
        let optional = |name| match var(name) {
            // A secret often ends with a line break
            Ok(value) => Ok(Some(value.trim().to_string()).filter(|value| !value.is_empty())),
            Err(VarError::NotPresent) => Ok(None),
            // Drop the original error, it contains the value and thereby possibly a token
            Err(VarError::NotUnicode(_)) => Err(ConfigError::Invalid {
                name,
                reason: "contains invalid characters".to_string(),
            }),
        };
        // For tokens and URLs: a line break inside is a mistake, and Url would silently remove it
        let optional_word = |name| match optional(name)? {
            Some(value) if value.contains(|c: char| c.is_whitespace() || c.is_control()) => {
                Err(ConfigError::Invalid {
                    name,
                    reason: "contains whitespace or control characters".to_string(),
                })
            }
            value => Ok(value),
        };
        let required_word = |name| optional_word(name)?.ok_or(ConfigError::Missing(name));
        let number = |name, default| match optional(name)? {
            Some(value) => value.parse::<u8>().map_err(|_| ConfigError::Invalid {
                name,
                reason: format!("expected a number from {} to {}", u8::MIN, u8::MAX),
            }),
            None => Ok(default),
        };
        // Both clients send a token, so never let them use an unencrypted connection
        let https = |name, url: String| match Url::parse(&url) {
            Ok(parsed) if parsed.scheme() == "https" => Ok(url),
            _ => Err(ConfigError::Invalid {
                name,
                reason: "expected a valid https:// URL".to_string(),
            }),
        };

        // Required: Tibber Access Token
        let tibber_access_token = required_word("TIBBER_ACCESS_TOKEN")?;

        // Optional: Tibber API URL (default: official API endpoint)
        let tibber_api_url = match optional_word("TIBBER_API_URL")? {
            Some(url) => https("TIBBER_API_URL", url)?,
            None => "https://api.tibber.com/v1-beta/gql".to_string(),
        };

        // Optional: Tibber Price Resolution (default: hourly prices)
        let tibber_price_resolution = match optional("TIBBER_PRICE_RESOLUTION")?.as_deref() {
            None | Some("HOURLY") => PriceResolution::Hourly,
            Some("QUARTER_HOURLY") => PriceResolution::QuarterHourly,
            // Do not show the value, it possibly contains a token
            Some(_) => {
                return Err(ConfigError::Invalid {
                    name: "TIBBER_PRICE_RESOLUTION",
                    reason: "expected HOURLY or QUARTER_HOURLY".to_string(),
                });
            }
        };

        // Required: Shelly API Token
        let shelly_api_token = required_word("SHELLY_API_TOKEN")?;

        // Required: Shelly API URL
        let shelly_api_url = https("SHELLY_API_URL", required_word("SHELLY_API_URL")?)?;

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

fn open_dotenv(path: &str) -> io::Result<File> {
    // Without access to the directory, the file counts as missing. This check does not follow links,
    // so a link to a file without access is still an error
    if let Err(error) = fs::symlink_metadata(path)
        && error.kind() == io::ErrorKind::PermissionDenied
    {
        log::warn!("Ignoring a possible .env file: no access to the start directory");
        return Err(io::ErrorKind::NotFound.into());
    }

    let metadata = fs::metadata(path)?;
    // Check before opening, a directory without access and any directory on Windows report a missing
    // permission instead
    if metadata.is_dir() {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    // Check before opening, a named pipe blocks until another program writes to it
    if !metadata.is_file() && !is_null_device(&metadata) {
        return Err(io::Error::other("not a regular file"));
    }

    File::open(path)
}

/// Mounting /dev/null over a file is a common way to hide it from a container
#[cfg(unix)]
fn is_null_device(metadata: &Metadata) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    // Compare the device and not the path, a mount keeps the path of the hidden file
    metadata.file_type().is_char_device()
        && fs::metadata("/dev/null").is_ok_and(|null| null.rdev() == metadata.rdev())
}

#[cfg(not(unix))]
fn is_null_device(_: &Metadata) -> bool {
    false
}

/// Returns nothing if there is no file to read
fn read_dotenv(file: io::Result<impl Read>) -> Result<Option<String>, ConfigError> {
    match file.and_then(io::read_to_string) {
        // dotenvy's iterator fails on a byte order mark and on whitespace at the end of the file
        Ok(content) => Ok(Some(
            shorten_space_before_hash(content.trim_start_matches('\u{feff}')) + "\n",
        )),
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound => Ok(None),
            // Docker creates a directory if the file to mount does not exist
            io::ErrorKind::IsADirectory => {
                log::warn!("Ignoring .env: it is a directory");
                Ok(None)
            }
            _ => Err(ConfigError::DotenvUnreadable(error)),
        },
    }
}

/// dotenvy misses a comment after an even number of spaces, so a quote in it would hide the next lines
fn shorten_space_before_hash(content: &str) -> String {
    // The characters that dotenvy accepts before a comment
    let is_space = |c: char| c.is_whitespace() && c != '\n' && c != '\r';

    content
        .split('#')
        .map(|part| match part.trim_end_matches(is_space) {
            trimmed if trimmed.len() < part.len() => format!("{trimmed} "),
            _ => part.to_string(),
        })
        .collect::<Vec<_>>()
        .join("#")
}

/// Many tools also read the .env file of a parent directory, so the user may expect this here too
fn find_dotenv_in_parents() -> Option<PathBuf> {
    env::current_dir()
        .ok()?
        .ancestors()
        .skip(1)
        .map(|dir| dir.join(".env"))
        .find(|path| path.is_file())
}

fn parse_dotenv(content: &str) -> Result<HashMap<String, String>, ConfigError> {
    let mut vars = HashMap::new();

    for var in dotenvy::from_read_iter(content.as_bytes()) {
        // Drop the original error, it contains the line and thereby possibly a token
        let (name, value) = var.map_err(|_| ConfigError::DotenvInvalid)?;
        // Setting such a variable panics, and the message contains the value
        if value.contains('\0') {
            return Err(ConfigError::DotenvInvalid);
        }
        // dotenvy sets the first value, but inserts the last one where another value refers to $NAME
        if vars.insert(name.clone(), value).is_some() {
            return Err(ConfigError::DotenvRepeated(name));
        }
    }

    Ok(vars)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::with_causes;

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
    fn uses_defaults_for_missing_and_blank_variables() {
        let blank = |value| {
            vec![
                ("TIBBER_API_URL", value),
                ("TIBBER_PRICE_RESOLUTION", value),
                ("MAX_RETRIES", value),
                ("RETRY_DELAY_SECONDS", value),
            ]
        };

        for vars in [vec![], blank(""), blank(" \n")] {
            let config = load_with(&vars).ok().unwrap();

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
    fn rejects_blank_required_variable() {
        for (name, _) in REQUIRED {
            for value in ["", " ", "\n"] {
                assert_eq!(
                    load_with(&[(name, value)]).err(),
                    Some(format!("{name} environment variable must be set"))
                );
            }
        }
    }

    #[test]
    fn rejects_invalid_number() {
        for name in ["MAX_RETRIES", "RETRY_DELAY_SECONDS"] {
            for value in ["abc", "-1", "256", "1.5", "1 2"] {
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
    fn rejects_url_without_https() {
        for name in ["TIBBER_API_URL", "SHELLY_API_URL"] {
            for value in ["http://api.example", "api.example", "https://"] {
                assert_eq!(
                    load_with(&[(name, value)]).err(),
                    Some(format!(
                        "{name} environment variable is invalid: expected a valid https:// URL"
                    ))
                );
            }
        }
    }

    #[test]
    fn removes_whitespace_around_values() {
        let config = load_with(&[
            ("TIBBER_ACCESS_TOKEN", "tibber-token\n"),
            ("TIBBER_API_URL", " https://tibber.example/gql\t"),
            ("TIBBER_PRICE_RESOLUTION", "QUARTER_HOURLY\n"),
            ("SHELLY_API_TOKEN", " shelly-token\r\n"),
            ("SHELLY_API_URL", "https://shelly.example/v2 "),
            ("MAX_RETRIES", "7\n"),
            ("RETRY_DELAY_SECONDS", " 9 "),
        ])
        .ok()
        .unwrap();

        assert_eq!(config.tibber_access_token, "tibber-token");
        assert_eq!(config.tibber_api_url, "https://tibber.example/gql");
        assert_eq!(
            config.tibber_price_resolution,
            PriceResolution::QuarterHourly
        );
        assert_eq!(config.shelly_api_token, "shelly-token");
        assert_eq!(config.shelly_api_url, "https://shelly.example/v2");
        assert_eq!(config.max_retries, 7);
        assert_eq!(config.retry_delay_seconds, 9);
    }

    #[test]
    fn rejects_whitespace_and_control_characters_in_tokens_and_urls() {
        for name in [
            "TIBBER_ACCESS_TOKEN",
            "TIBBER_API_URL",
            "SHELLY_API_TOKEN",
            "SHELLY_API_URL",
        ] {
            for value in [
                // A misplaced quote in the .env file can pull the next line into the value
                "https://api.example/v2\nMAX_RETRIES=5",
                "https://api.example/v2 secret",
                "https://api.example/\tv2",
                "https://api.example/v2\u{7f}",
            ] {
                assert_eq!(
                    load_with(&[(name, value)]).err(),
                    Some(format!(
                        "{name} environment variable is invalid: \
                         contains whitespace or control characters"
                    )),
                    "{value:?}"
                );
            }
        }
    }

    #[test]
    fn reads_price_resolution() {
        for (value, expected) in [
            ("HOURLY", PriceResolution::Hourly),
            ("QUARTER_HOURLY", PriceResolution::QuarterHourly),
        ] {
            let config = load_with(&[("TIBBER_PRICE_RESOLUTION", value)])
                .ok()
                .unwrap();

            assert_eq!(config.tibber_price_resolution, expected);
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

    fn dotenv(content: &[u8]) -> Result<HashMap<String, String>, ConfigError> {
        read_dotenv(Ok(content)).and_then(|content| parse_dotenv(&content.unwrap()))
    }

    /// Loads the variables of the process together with the content of a .env file
    fn load_sources(vars: &[(&str, &str)], content: &[u8]) -> Result<Config, ConfigError> {
        let vars: HashMap<_, _> = vars.iter().copied().collect();

        Config::from_sources(
            |name| {
                let value = vars.get(name).ok_or(VarError::NotPresent)?;
                Ok(value.to_string())
            },
            &dotenv(content)?,
        )
    }

    #[test]
    fn completes_variables_from_dotenv_file() {
        for vars in [&[][..], &[("MAX_RETRIES", "")], &[("MAX_RETRIES", " ")]] {
            let vars = [&REQUIRED, vars].concat();

            let config = load_sources(&vars, b"MAX_RETRIES=7\n").ok().unwrap();

            assert_eq!(config.max_retries, 7);
        }
    }

    #[test]
    fn prefers_variable_over_dotenv_file() {
        let vars = [&REQUIRED[..], &[("MAX_RETRIES", "1")]].concat();

        let config = load_sources(&vars, b"MAX_RETRIES=7\n").ok().unwrap();

        assert_eq!(config.max_retries, 1);
    }

    #[test]
    fn accepts_dotenv_file_with_harmless_start_or_end() {
        for content in [
            "MAX_RETRIES=7",
            "MAX_RETRIES=7 ",
            "MAX_RETRIES=7\n ",
            "MAX_RETRIES=7\r\n\t",
            "\u{feff}MAX_RETRIES=7\n",
        ] {
            let vars = dotenv(content.as_bytes()).unwrap();

            assert_eq!(vars["MAX_RETRIES"], "7", "{content:?}");
        }
    }

    #[test]
    fn accepts_quote_in_comment_after_value() {
        for space in [" ", "  ", "    ", "\t\t", " \t", "\u{a0} "] {
            for comment in ["# don't share", "# 5\" display"] {
                // A second quote used to hide the lines in between, a missing one made the file invalid
                for end in ["", "# it's 5\" wide\n"] {
                    let content =
                        format!("TIBBER_ACCESS_TOKEN=token{space}{comment}\nMAX_RETRIES=7\n{end}");

                    let vars = dotenv(content.as_bytes())
                        .unwrap_or_else(|error| panic!("{content:?}: {error}"));

                    assert_eq!(vars["TIBBER_ACCESS_TOKEN"], "token", "{content:?}");
                    assert_eq!(
                        vars.get("MAX_RETRIES").map(String::as_str),
                        Some("7"),
                        "{content:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn keeps_hash_inside_value() {
        for (content, value) in [
            ("TIBBER_ACCESS_TOKEN=to#ken", "to#ken"),
            ("TIBBER_ACCESS_TOKEN=token#", "token#"),
            ("TIBBER_ACCESS_TOKEN='#token'  # comment", "#token"),
        ] {
            let vars = dotenv(content.as_bytes()).unwrap();

            assert_eq!(vars["TIBBER_ACCESS_TOKEN"], value, "{content:?}");
        }
    }

    #[test]
    fn accepts_missing_dotenv_file() {
        let content = read_dotenv(open_dotenv("does/not/exist/.env")).unwrap();

        assert_eq!(content, None);
    }

    #[test]
    fn ignores_directory_instead_of_dotenv_file() {
        let content = read_dotenv(open_dotenv("src")).unwrap();

        assert_eq!(content, None);
    }

    #[test]
    fn rejects_invalid_dotenv_file_without_revealing_its_content() {
        for content in [
            "TIBBER_ACCESS_TOKEN=secret abc",
            "TIBBER_ACCESS_TOKEN=\"secret\nMAX_RETRIES=1",
            "TIBBER_ACCESS_TOKEN secret",
            "TIBBER_ACCESS_TOKEN=secret\0abc",
        ] {
            let error = dotenv(content.as_bytes()).unwrap_err();

            assert_eq!(
                with_causes(&error),
                ".env file is invalid: a line cannot be parsed (not shown, it may contain a token)"
            );
            assert!(!format!("{error:?}").contains("secret"));
        }
    }

    #[test]
    fn rejects_repeated_name_in_dotenv_file() {
        for content in [
            "MAX_RETRIES=1\nMAX_RETRIES=2",
            "MAX_RETRIES=1\nMAX_RETRIES=1",
            "MAX_RETRIES=\"\"\nRETRY_DELAY_SECONDS=5\nMAX_RETRIES=2",
            "MAX_RETRIES=1\nexport MAX_RETRIES=2",
        ] {
            assert_eq!(
                dotenv(content.as_bytes()).map_err(|error| with_causes(&error)),
                Err(".env file is invalid: MAX_RETRIES is set more than once".to_string()),
                "{content:?}"
            );
        }
    }

    #[test]
    fn rejects_unreadable_dotenv_file() {
        let error = dotenv(b"TIBBER_ACCESS_TOKEN=secret\xff").unwrap_err();

        assert_eq!(
            with_causes(&error),
            ".env file cannot be read: stream did not contain valid UTF-8"
        );
    }
}
