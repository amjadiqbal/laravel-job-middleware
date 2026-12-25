//! Laravel's queue job middleware for [Laravel Rust](https://github.com/laravel/rust-framework).
//!
//! Laravel Rust 0.5 lets a job list [`Middleware`](laravel::queue::Middleware), but ships none:
//! its guide says to build one "around a cache lock". This crate ships the set Laravel PHP has in
//! `Illuminate\Queue\Middleware`, with the same names and behaviour:
//!
//! | Middleware | What it does |
//! | --- | --- |
//! | [`WithoutOverlapping`] | One job per key at a time, across every worker (a cache lock) |
//! | [`RateLimited`] | At most `n` jobs per span; the rest are released until there is room |
//! | [`ThrottlesExceptions`] | After `n` errors, stop calling a failing service for a while |
//! | [`Skip`] | Delete the job when a condition holds |
//! | [`FailOnException`] | Fail the job for good on errors that a retry can't fix |
//! | [`Funnel`] | At most `n` jobs of a kind running at once (PHP's `Redis::funnel`, core #1458) |
//!
//! ```ignore
//! use laravel::prelude::*;
//! use laravel::queue::{IntoMiddleware, Queueable, job};
//! use laravel::rate_limit::Limit;
//! use laravel_job_middleware::{RateLimited, ThrottlesExceptions, WithoutOverlapping};
//!
//! #[derive(Queueable)]
//! pub struct SyncInvoices {
//!     pub account_id: i64,
//! }
//!
//! #[job(retry_for = 1.hours(), max_errors = 5)]
//! impl SyncInvoices {
//!     fn middleware(&self) -> impl IntoMiddleware {
//!         (
//!             WithoutOverlapping::new(self.account_id).release_after(10.seconds()),
//!             RateLimited::new("stripe", Limit::per_second(20)),
//!             ThrottlesExceptions::new(10, 5.minutes()).by("stripe"),
//!         )
//!     }
//!
//!     async fn handle(self) -> laravel::Result<()> {
//!         // Call Stripe...
//!         Ok(())
//!     }
//! }
//! ```
//!
//! Every middleware keeps its state in the application's [cache](laravel::cache): use a shared
//! store (`database` or `redis`) when more than one worker runs. The `memory` store only
//! coordinates jobs within one process.
//!
//! Releases count as tries. A job that may be released often should set `retry_for` (and
//! `max_errors`) instead of `tries`, as the Laravel Rust queue guide explains.

#![cfg_attr(docsrs, feature(doc_cfg))]

mod fail;
mod funnel;
mod overlap;
mod rate;
mod skip;
mod store;
mod throttle;

pub use fail::FailOnException;
pub use funnel::Funnel;
pub use overlap::WithoutOverlapping;
pub use rate::RateLimited;
pub use skip::Skip;
pub use throttle::ThrottlesExceptions;

/// The prefix of every cache key and lock name this crate writes.
pub const PREFIX: &str = "laravel-job-middleware";

/// A job's own key: `{kind}:{job name}:{key}`, or `{kind}:{key}` when it is shared between job
/// types.
pub(crate) fn key(kind: &str, job: &str, key: &str, shared: bool) -> String {
    if shared {
        format!("{PREFIX}:{kind}:{key}")
    } else {
        format!("{PREFIX}:{kind}:{job}:{key}")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn keys() {
        assert_eq!(
            super::key("overlap", "app::Job", "7", false),
            "laravel-job-middleware:overlap:app::Job:7"
        );
        assert_eq!(
            super::key("overlap", "app::Job", "7", true),
            "laravel-job-middleware:overlap:7"
        );
    }
}
