use crate::http;
use crate::retry::RetryError;
use reqwest::StatusCode;
use std::error::Error;
use std::fmt;

#[derive(Debug)]
pub enum TibberError {
    RequestFailed(reqwest::Error),
    Redirected(StatusCode),
    JsonParseFailed(serde_json::Error),
    ApiError { message: String, permanent: bool },
    NoHomesFound,
    NoPriceFound,
}

impl fmt::Display for TibberError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TibberError::RequestFailed(_) => write!(f, "HTTP request failed"),
            TibberError::Redirected(status) => write!(
                f,
                "Tibber API answered with a redirect ({status}), which is not followed"
            ),
            TibberError::JsonParseFailed(_) => write!(f, "JSON parsing failed"),
            TibberError::ApiError { message, .. } => write!(f, "Tibber API error: {}", message),
            TibberError::NoHomesFound => write!(f, "No homes found in response"),
            TibberError::NoPriceFound => write!(f, "No home with a current price in response"),
        }
    }
}

impl Error for TibberError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            TibberError::RequestFailed(err) => Some(err),
            TibberError::JsonParseFailed(err) => Some(err),
            _ => None,
        }
    }
}

impl RetryError for TibberError {
    fn is_permanent(&self) -> bool {
        match self {
            TibberError::RequestFailed(err) => http::is_permanent(err),
            TibberError::ApiError { permanent, .. } => *permanent,
            _ => false,
        }
    }
}

impl From<reqwest::Error> for TibberError {
    fn from(err: reqwest::Error) -> Self {
        TibberError::RequestFailed(err)
    }
}

impl From<serde_json::Error> for TibberError {
    fn from(err: serde_json::Error) -> Self {
        TibberError::JsonParseFailed(err)
    }
}
