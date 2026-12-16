use std::time::Duration;

// reqwest has no timeout by default, so a server that never answers would block the run and its retries
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
