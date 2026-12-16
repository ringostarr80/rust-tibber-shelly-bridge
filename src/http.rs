use reqwest::StatusCode;
use std::time::Duration;

// reqwest has no timeout by default, so a server that never answers would block the run and its retries
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

pub fn is_permanent(error: &reqwest::Error) -> bool {
    let rejected = error.status().is_some_and(|status| {
        status.is_client_error()
            && status != StatusCode::REQUEST_TIMEOUT
            && status != StatusCode::TOO_MANY_REQUESTS
    });

    // A builder error means that the request is invalid and was never sent
    rejected || error.is_builder()
}
