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
    let mut attempt = 0;

    loop {
        let error = match operation().await {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };

        if attempt == max_retries || error.is_permanent() {
            return Err(error);
        }

        attempt += 1;
        log::warn!(
            "Retry attempt {}/{} after error: {}",
            attempt,
            max_retries,
            with_causes(&error)
        );

        sleep(Duration::from_secs(delay_seconds as u64)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::fmt;
    use tokio::time::Instant;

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

    #[tokio::test(start_paused = true)]
    async fn waits_before_every_retry() {
        for max_retries in [0, 1, u8::MAX] {
            let attempts = Cell::new(0);
            let operation = || {
                attempts.set(attempts.get() + 1);
                async { Err::<(), _>(TestError::Temporary) }
            };
            let start = Instant::now();

            let result = retry_with_backoff(operation, max_retries, 5).await;

            assert_eq!(result, Err(TestError::Temporary));
            assert_eq!(attempts.get(), u64::from(max_retries) + 1);
            assert_eq!(start.elapsed().as_secs(), u64::from(max_retries) * 5);
        }
    }
}
