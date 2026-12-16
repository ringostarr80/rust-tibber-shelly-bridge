use crate::error::with_causes;
use std::error::Error;
use std::future::Future;
use tokio::time::{Duration, sleep};

pub trait RetryError: Error {
    /// Whether every further attempt is bound to fail the same way
    fn is_permanent(&self) -> bool;
}

pub async fn retry_with_backoff<F, Fut, T, E>(
    operation: F,
    max_retries: u8,
    delay_seconds: u8,
) -> Result<T, E>
where
    F: Fn() -> Fut,
    Fut: Future<Output = Result<T, E>>,
    E: RetryError,
{
    // 1. try
    let mut last_error = match operation().await {
        Ok(result) => return Ok(result),
        Err(e) => Some(e),
    };

    // retries
    for attempt in 1..=max_retries {
        if last_error.as_ref().is_some_and(E::is_permanent) {
            break;
        }

        log::warn!(
            "Retry attempt {}/{} after error: {}",
            attempt,
            max_retries,
            with_causes(last_error.as_ref().unwrap())
        );

        sleep(Duration::from_secs(delay_seconds as u64)).await;

        last_error = match operation().await {
            Ok(result) => return Ok(result),
            Err(e) => Some(e),
        };
    }

    // All retries failed or would be pointless, return last error
    Err(last_error.unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fmt;

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum TestError {
        Temporary,
        Permanent,
    }

    impl fmt::Display for TestError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{self:?}")
        }
    }

    impl Error for TestError {}

    impl RetryError for TestError {
        fn is_permanent(&self) -> bool {
            *self == TestError::Permanent
        }
    }

    async fn run(results: &[Result<(), TestError>]) -> (Result<(), TestError>, usize) {
        let attempts = Cell::new(0);
        let operation = || {
            let result = results[attempts.get()];
            attempts.set(attempts.get() + 1);
            async move { result }
        };

        let result = retry_with_backoff(operation, 3, 5).await;

        (result, attempts.get())
    }

    #[tokio::test(start_paused = true)]
    async fn repeats_temporary_error_until_success() {
        let temporary = Err(TestError::Temporary);

        assert_eq!(run(&[temporary, temporary, Ok(())]).await, (Ok(()), 3));
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_after_last_retry() {
        let temporary = Err(TestError::Temporary);

        assert_eq!(run(&[temporary; 4]).await, (temporary, 4));
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_at_once_on_permanent_error() {
        let permanent = Err(TestError::Permanent);

        assert_eq!(run(&[permanent; 4]).await, (permanent, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_when_error_becomes_permanent() {
        let permanent = Err(TestError::Permanent);
        let results = [Err(TestError::Temporary), permanent, permanent, permanent];

        assert_eq!(run(&results).await, (permanent, 2));
    }
}
