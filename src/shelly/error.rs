use crate::http;
use crate::retry::RetryError;
use reqwest::StatusCode;
use std::error::Error;
use std::fmt;

#[derive(Debug)]
pub enum ShellyError {
    RequestFailed(reqwest::Error),
    Redirected(StatusCode),
    JsonParseFailed(serde_json::Error),
}

impl fmt::Display for ShellyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShellyError::RequestFailed(_) => write!(f, "HTTP request failed"),
            ShellyError::Redirected(status) => write!(
                f,
                "Shelly API answered with a redirect ({status}), which is not followed"
            ),
            ShellyError::JsonParseFailed(_) => write!(f, "JSON parsing failed"),
        }
    }
}

impl Error for ShellyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            ShellyError::RequestFailed(err) => Some(err),
            ShellyError::Redirected(_) => None,
            ShellyError::JsonParseFailed(err) => Some(err),
        }
    }
}

impl RetryError for ShellyError {
    fn is_permanent(&self) -> bool {
        match self {
            ShellyError::RequestFailed(err) => http::is_permanent(err),
            ShellyError::Redirected(_) | ShellyError::JsonParseFailed(_) => false,
        }
    }
}

impl From<reqwest::Error> for ShellyError {
    fn from(err: reqwest::Error) -> Self {
        ShellyError::RequestFailed(err)
    }
}

impl From<serde_json::Error> for ShellyError {
    fn from(err: serde_json::Error) -> Self {
        ShellyError::JsonParseFailed(err)
    }
}
