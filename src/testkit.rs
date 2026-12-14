//! Test-only ways to fail loudly.
//!
//! The crate denies `clippy::unwrap_used`, `clippy::expect_used` and
//! `clippy::panic`, so a test cannot unwrap, expect or panic to report
//! a failure. It says `or_die` instead: the value comes back, or the
//! test ends with the message the test wrote.
//!
//! `unreachable!` rather than `panic!`, because the branch is
//! unreachable in a passing run — the value came from a call the test
//! just made, with arguments it controls — and because the message
//! that comes out is the one the test wrote, not a bare `called
//! Option::unwrap() on a None value`.

/// The value inside, or the end of the test.
pub trait OrDie {
    /// The value inside.
    type Value;

    /// The value inside, or the end of the test with this message.
    fn or_die(self, message: &str) -> Self::Value;
}

impl<T> OrDie for Option<T> {
    type Value = T;

    fn or_die(self, message: &str) -> T {
        let Some(value) = self else {
            unreachable!("{message}");
        };
        value
    }
}

impl<T, E: std::fmt::Debug> OrDie for Result<T, E> {
    type Value = T;

    fn or_die(self, message: &str) -> T {
        match self {
            Ok(value) => value,
            Err(err) => unreachable!("{message}: {err:?}"),
        }
    }
}
