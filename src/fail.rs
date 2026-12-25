//! `FailOnException`: fail for good on errors a retry can't fix.

use std::fmt;
use std::sync::Arc;

use laravel::queue::{Attempt, Middleware, Next};

type Matcher = Arc<dyn Fn(&laravel::Error) -> bool + Send + Sync>;

/// Fails the job for good, without retrying it, when `handle` returns an error that matches, like
/// Laravel's `FailOnException`. Other errors fail the attempt as usual, so the job is retried.
///
/// ```ignore
/// fn middleware(&self) -> impl IntoMiddleware {
///     FailOnException::new()
///         .on::<AccountClosed>()
///         .when(|error| error.to_string().contains("card_declined"))
/// }
/// ```
///
/// The job's `failed` hook runs with the error.
#[derive(Clone, Default)]
#[must_use]
pub struct FailOnException {
    matchers: Vec<Matcher>,
}

impl FailOnException {
    /// A middleware with nothing to match yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Match errors of type `E` (anywhere in the error's chain).
    pub fn on<E: std::error::Error + Send + Sync + 'static>(mut self) -> Self {
        self.matchers
            .push(Arc::new(|error: &laravel::Error| error.is::<E>()));
        self
    }

    /// Match errors the callback accepts.
    pub fn when(
        mut self,
        matches: impl Fn(&laravel::Error) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.matchers.push(Arc::new(matches));
        self
    }

    /// Match every error: the job is never retried after an error.
    pub fn always(self) -> Self {
        self.when(|_| true)
    }

    /// Whether this middleware fails the job for `error`.
    #[must_use]
    pub fn matches(&self, error: &laravel::Error) -> bool {
        self.matchers.iter().any(|m| m(error))
    }
}

impl fmt::Debug for FailOnException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FailOnException")
            .field("matchers", &self.matchers.len())
            .finish()
    }
}

impl Middleware for FailOnException {
    async fn handle(self, attempt: &Attempt, next: Next) -> laravel::Result<()> {
        match next.run().await {
            Err(error) if self.matches(&error) => {
                attempt.fail(error);
                Ok(())
            }
            other => other,
        }
    }
}
