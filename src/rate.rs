//! `RateLimited`: at most `n` jobs per span.

use std::time::Duration;

use laravel::queue::{Attempt, Middleware, Next};
use laravel::rate_limit::{self, Limit};
use laravel::time::ExactDuration;

/// Runs at most a [`Limit`] of jobs for a key, like Laravel's `RateLimited`. A job over the limit
/// is released until the limit has room again (plus 3 seconds, as PHP does), or deleted with
/// [`dont_release`](Self::dont_release).
///
/// ```ignore
/// fn middleware(&self) -> impl IntoMiddleware {
///     // 500 backups an hour for each user.
///     RateLimited::new("backups", Limit::per_hour(500)).by(self.user_id)
/// }
/// ```
///
/// Unlike returning core's `TooManyAttempts` from `handle`, the limit is counted before `handle`
/// runs, the release delay comes from the limit, and the job may be deleted instead.
#[derive(Debug, Clone)]
#[must_use]
pub struct RateLimited {
    name: String,
    by: Option<String>,
    limit: Limit,
    release: bool,
    extra: ExactDuration,
}

impl RateLimited {
    /// A limit named `name`, shared by every job that uses the same name.
    pub fn new(name: impl ToString, limit: Limit) -> Self {
        Self {
            name: name.to_string(),
            by: None,
            limit,
            release: true,
            extra: ExactDuration::from(Duration::from_secs(3)),
        }
    }

    /// Count the limit separately for each value, such as a user's ID (PHP's `Limit::by`).
    pub fn by(mut self, key: impl ToString) -> Self {
        self.by = Some(key.to_string());
        self
    }

    /// Delete a job over the limit instead of releasing it.
    pub fn dont_release(mut self) -> Self {
        self.release = false;
        self
    }

    /// Wait this much longer than the limit asks before the job runs again (3 seconds by
    /// default).
    pub fn release_padding(mut self, extra: impl Into<ExactDuration>) -> Self {
        self.extra = extra.into();
        self
    }

    /// The rate-limit key this middleware counts.
    #[must_use]
    pub fn limit_key(&self) -> String {
        let key = match &self.by {
            Some(by) => format!("{}:{by}", self.name),
            None => self.name.clone(),
        };
        crate::key("rate", "", &key, true)
    }
}

impl Middleware for RateLimited {
    async fn handle(self, attempt: &Attempt, next: Next) -> laravel::Result<()> {
        match rate_limit::attempt(&self.limit_key(), self.limit).await? {
            Ok(_) => next.run().await,
            Err(over) => {
                if self.release {
                    attempt.release(ExactDuration::from(*over.retry_after() + *self.extra));
                } else {
                    attempt.delete();
                }
                Ok(())
            }
        }
    }
}
