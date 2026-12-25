//! `ThrottlesExceptions`: back off from a failing service.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use laravel::queue::{Attempt, Middleware, Next};
use laravel::rate_limit::{self, Limit};
use laravel::time::ExactDuration;

type Matcher = Arc<dyn Fn(&laravel::Error) -> bool + Send + Sync>;

/// Stops calling a failing service for a while once jobs have hit `max_errors` errors within
/// `decay`, like Laravel's `ThrottlesExceptions`.
///
/// - While the throttle is closed, an error is counted and the job is released after
///   [`backoff`](Self::backoff) (immediately by default) instead of failing the attempt.
/// - Once `max_errors` errors are counted within `decay`, jobs are released without running
///   until `decay` has passed (plus 3 seconds, as PHP does).
/// - A success clears the count.
///
/// ```ignore
/// #[job(retry_for = 30.minutes())]
/// impl ChargeCard {
///     fn middleware(&self) -> impl IntoMiddleware {
///         ThrottlesExceptions::new(10, 5.minutes())
///             .by("stripe")
///             .backoff(1.minutes())
///             .when(|error| error.to_string().contains("timeout"))
///     }
///     // ...
/// }
/// ```
///
/// The count is kept per job type, or per [`by`](Self::by) key, in the default cache store.
#[derive(Clone)]
#[must_use]
pub struct ThrottlesExceptions {
    max_errors: u32,
    decay: ExactDuration,
    by: Option<String>,
    backoff: ExactDuration,
    when: Option<Matcher>,
    delete_when: Option<Matcher>,
    report: Option<Matcher>,
}

impl ThrottlesExceptions {
    /// Open the throttle after `max_errors` errors within `decay`.
    ///
    /// # Panics
    ///
    /// Panics when `max_errors` is zero.
    pub fn new(max_errors: u32, decay: impl Into<ExactDuration>) -> Self {
        assert!(max_errors > 0, "max_errors must be at least 1");
        Self {
            max_errors,
            decay: decay.into(),
            by: None,
            backoff: ExactDuration::from(Duration::ZERO),
            when: None,
            delete_when: None,
            report: None,
        }
    }

    /// Count errors under this key instead of the job type, so jobs that call the same service
    /// share one throttle.
    pub fn by(mut self, key: impl ToString) -> Self {
        self.by = Some(key.to_string());
        self
    }

    /// Release a job after this delay when it fails while the throttle is still closed.
    pub fn backoff(mut self, delay: impl Into<ExactDuration>) -> Self {
        self.backoff = delay.into();
        self
    }

    /// Throttle only the errors the callback accepts. Other errors fail the attempt as usual.
    pub fn when(
        mut self,
        matches: impl Fn(&laravel::Error) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.when = Some(Arc::new(matches));
        self
    }

    /// Delete the job, instead of releasing it, on errors the callback accepts.
    pub fn delete_when(
        mut self,
        matches: impl Fn(&laravel::Error) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.delete_when = Some(Arc::new(matches));
        self
    }

    /// Report every throttled error to the application's error reporters.
    pub fn report(self) -> Self {
        self.report_when(|_| true)
    }

    /// Report the throttled errors the callback accepts.
    pub fn report_when(
        mut self,
        matches: impl Fn(&laravel::Error) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.report = Some(Arc::new(matches));
        self
    }

    /// The rate-limit key this middleware counts for a job named `job`.
    #[must_use]
    pub fn limit_key(&self, job: &str) -> String {
        match &self.by {
            Some(by) => crate::key("throttle", "", by, true),
            None => crate::key("throttle", job, "", false),
        }
    }

    fn limit(&self) -> Limit {
        Limit::per(self.max_errors, self.decay)
    }
}

impl fmt::Debug for ThrottlesExceptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThrottlesExceptions")
            .field("max_errors", &self.max_errors)
            .field("decay", &self.decay)
            .field("by", &self.by)
            .field("backoff", &self.backoff)
            .finish_non_exhaustive()
    }
}

impl Middleware for ThrottlesExceptions {
    async fn handle(self, attempt: &Attempt, next: Next) -> laravel::Result<()> {
        let key = self.limit_key(attempt.name());
        let limit = self.limit();

        if let Err(open) = rate_limit::check(&key, limit).await? {
            let wait = *open.retry_after() + Duration::from_secs(3);
            attempt.release(ExactDuration::from(wait));
            return Ok(());
        }

        match next.run().await {
            Ok(()) => rate_limit::clear(&key).await,
            Err(error) => {
                if self.when.as_ref().is_some_and(|when| !when(&error)) {
                    return Err(error);
                }
                if self
                    .delete_when
                    .as_ref()
                    .is_some_and(|delete| delete(&error))
                {
                    attempt.delete();
                    return Ok(());
                }
                rate_limit::hit(&key, limit).await?;
                if self.report.as_ref().is_some_and(|report| report(&error)) {
                    laravel::report(error);
                }
                attempt.release(self.backoff);
                Ok(())
            }
        }
    }
}
