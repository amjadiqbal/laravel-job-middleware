//! `Skip`: delete the job when a condition holds.

use laravel::queue::{Attempt, Middleware, Next};

/// Deletes the job without running it when a condition holds, like Laravel's `Skip`.
///
/// ```ignore
/// fn middleware(&self) -> impl IntoMiddleware {
///     Skip::when(self.order.cancelled)
/// }
/// ```
#[derive(Debug, Clone, Copy)]
#[must_use]
pub struct Skip {
    skip: bool,
}

impl Skip {
    /// Skip the job when `condition` is true.
    pub const fn when(condition: bool) -> Self {
        Self { skip: condition }
    }

    /// Skip the job unless `condition` is true.
    pub const fn unless(condition: bool) -> Self {
        Self { skip: !condition }
    }

    /// Whether this middleware skips the job.
    #[must_use]
    pub const fn skips(&self) -> bool {
        self.skip
    }
}

impl Middleware for Skip {
    async fn handle(self, attempt: &Attempt, next: Next) -> laravel::Result<()> {
        if self.skip {
            attempt.delete();
            return Ok(());
        }
        next.run().await
    }
}
