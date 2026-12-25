//! `Funnel`: at most `n` jobs of one kind running at once.

use std::time::Duration;

use laravel::queue::{Attempt, Middleware, Next};
use laravel::time::ExactDuration;

/// Lets at most `limit` jobs with the same key run at once, across every worker, like PHP's
/// `Redis::funnel('key')->limit(n)`. A job that finds every slot taken is released back onto its
/// queue after [`release_after`](Self::release_after) (5 seconds by default).
///
/// It answers [laravel/rust-framework#1458](https://github.com/laravel/rust-framework/issues/1458)
/// (one worker for `default` and `bulk`, where `bulk` may only use one slot):
///
/// ```ignore
/// #[job(queue = "bulk", retry_for = 1.days())]
/// impl SendBulkMail {
///     fn middleware(&self) -> impl IntoMiddleware {
///         Funnel::new("bulk-mail", 1)
///     }
///     // ...
/// }
/// ```
///
/// Each slot is a cache lock (`{key}:0` to `{key}:{limit - 1}`), so the funnel works on any store
/// with locks. The key is shared between job types: every job that names it shares the slots.
#[derive(Debug, Clone)]
#[must_use]
pub struct Funnel {
    key: String,
    limit: u32,
    release_after: ExactDuration,
    expire_after: ExactDuration,
    store: Option<String>,
}

impl Funnel {
    /// At most `limit` jobs with this key at once.
    ///
    /// # Panics
    ///
    /// Panics when `limit` is zero.
    pub fn new(key: impl ToString, limit: u32) -> Self {
        assert!(limit > 0, "a funnel needs at least one slot");
        Self {
            key: key.to_string(),
            limit,
            release_after: ExactDuration::from(Duration::from_secs(5)),
            expire_after: ExactDuration::from(Duration::from_secs(60 * 60)),
            store: None,
        }
    }

    /// Release a job that finds no free slot after `delay`.
    pub fn release_after(mut self, delay: impl Into<ExactDuration>) -> Self {
        self.release_after = delay.into();
        self
    }

    /// How long a slot may be held before it expires on its own (one hour by default). Set it
    /// longer than the job's `timeout`.
    pub fn expire_after(mut self, ttl: impl Into<ExactDuration>) -> Self {
        self.expire_after = ttl.into();
        self
    }

    /// Keep the slots on this cache store instead of the default one.
    pub fn store(mut self, name: impl Into<String>) -> Self {
        self.store = Some(name.into());
        self
    }

    /// The lock name of slot `slot`.
    #[must_use]
    pub fn slot_name(&self, slot: u32) -> String {
        format!("{}:{slot}", crate::key("funnel", "", &self.key, true))
    }
}

impl Middleware for Funnel {
    async fn handle(self, attempt: &Attempt, next: Next) -> laravel::Result<()> {
        for slot in 0..self.limit {
            let lock = crate::store::lock(
                self.store.as_deref(),
                &self.slot_name(slot),
                self.expire_after,
            )?;
            if lock.acquire().await? {
                let result = next.run().await;
                let released = lock.release().await;
                result?;
                return released.map(|_| ());
            }
        }

        attempt.release(self.release_after);
        Ok(())
    }
}
