use std::error::Error;
use std::iter::successors;

pub fn with_causes(error: &dyn Error) -> String {
    successors(Some(error), |&error| error.source())
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt;

    #[derive(Debug)]
    struct TestError(&'static str, Option<Box<TestError>>);

    impl fmt::Display for TestError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.0)
        }
    }

    impl Error for TestError {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            self.1.as_deref().map(|cause| cause as _)
        }
    }

    #[test]
    fn lists_every_cause_after_the_error() {
        let refused = TestError("refused", None);
        let connect = TestError("connect failed", Some(Box::new(refused)));
        let request = TestError("request failed", Some(Box::new(connect)));

        assert_eq!(
            with_causes(&request),
            "request failed: connect failed: refused"
        );
    }

    #[test]
    fn leaves_error_without_cause_unchanged() {
        assert_eq!(with_causes(&TestError("refused", None)), "refused");
    }
}
