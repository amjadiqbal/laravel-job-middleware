//! `WithoutOverlapping`: one job per key at a time.

use std::time::Duration;

use laravel::queue::{Attempt, Middleware, Next};
use laravel::time::ExactDuration;

/// Runs at most one job per key at a time, across every worker, like Laravel's
/// `WithoutOverlapping`.
///
/// The middleware takes a cache lock named after the job and the key before `handle`, and
/// releases it when the attempt ends, however it ends. A job that finds the lock taken is
/// released back onto its queue (after [`release_after`](Self::release_after), immediately by
/// default), or deleted with [`dont_release`](Self::dont_release).
///
/// ```ignore
/// fn middleware(&self) -> impl IntoMiddleware {
///     WithoutOverlapping::new(self.user_id)
///         .release_after(30.seconds())
///         .expire_after(10.minutes())
/// }
/// ```
///
/// The lock expires after [`expire_after`](Self::expire_after) (one day by default) so a worker
/// that dies mid-job can't hold it for ever. Set it longer than the job's `timeout`.
#[derive(Debug, Clone)]
#[must_use]
pub struct WithoutOverlapping {
    key: String,
    release_after: Option<ExactDuration>,
    expire_after: ExactDuration,
    shared: bool,
    store: Option<String>,
}

impl WithoutOverlapping {
    /// A lock for `key`, such as the ID of the record the job changes. Jobs of the same type with
    /// the same key don't overlap.
    pub fn new(key: impl ToString) -> Self {
        Self {
            key: key.to_string(),
            release_after: Some(ExactDuration::from(Duration::ZERO)),
            expire_after: ExactDuration::from(Duration::from_secs(24 * 60 * 60)),
            shared: false,
            store: None,
        }
    }

    /// One lock for every dispatch of the job type, as `new("")` gives with PHP's default key.
    pub fn for_job() -> Self {
        Self::new("")
    }

    /// Release a job that finds the lock taken back onto its queue after `delay`.
    pub fn release_after(mut self, delay: impl Into<ExactDuration>) -> Self {
        self.release_after = Some(delay.into());
        self
    }

    /// Delete a job that finds the lock taken instead of releasing it.
    pub fn dont_release(mut self) -> Self {
        self.release_after = None;
        self
    }

    /// How long the lock may be held before it expires on its own.
    pub fn expire_after(mut self, ttl: impl Into<ExactDuration>) -> Self {
        self.expire_after = ttl.into();
        self
    }

    /// Share the lock with every job type that uses the same key, as PHP's `shared()` does.
    pub fn shared(mut self) -> Self {
        self.shared = true;
        self
    }

    /// Take the lock on this cache store instead of the default one.
    pub fn store(mut self, name: impl Into<String>) -> Self {
        self.store = Some(name.into());
        self
    }

    /// The lock name this middleware takes for a job named `job`.
    #[must_use]
    pub fn lock_name(&self, job: &str) -> String {
        crate::key("overlap", job, &self.key, self.shared)
    }
}

impl Middleware for WithoutOverlapping {
    async fn handle(self, attempt: &Attempt, next: Next) -> laravel::Result<()> {
        let lock = crate::store::lock(
            self.store.as_deref(),
            &self.lock_name(attempt.name()),
            self.expire_after,
        )?;

        if !lock.acquire().await? {
            match self.release_after {
                Some(delay) => attempt.release(delay),
                None => attempt.delete(),
            }
            return Ok(());
        }

        let result = next.run().await;
        let released = lock.release().await;
        result?;
        released.map(|_| ())
    }
}
