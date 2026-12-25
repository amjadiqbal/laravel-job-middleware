# laravel-job-middleware

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/amjadiqbal/laravel-job-middleware/main/art/banner-dark.png">
  <img alt="laravel-job-middleware: a signal-box track diagram with one section per job middleware" src="https://raw.githubusercontent.com/amjadiqbal/laravel-job-middleware/main/art/banner-light.png">
</picture>

Laravel's queue **job middleware** for [Laravel Rust](https://github.com/laravel/rust-framework).

[![crates.io](https://img.shields.io/crates/v/laravel-job-middleware.svg)](https://crates.io/crates/laravel-job-middleware)
[![docs.rs](https://docs.rs/laravel-job-middleware/badge.svg)](https://docs.rs/laravel-job-middleware)

Laravel Rust 0.5 lets a job list middleware, but ships none. Its queue guide says: *"To stop a job
from overlapping with itself, build a middleware around a cache lock."* Laravel PHP ships these in
`Illuminate\Queue\Middleware`, so every app ends up writing the same five middleware. This crate
is those five, with Laravel's names and behaviour, plus a funnel:

| Middleware | Laravel PHP | What it does |
|---|---|---|
| `WithoutOverlapping::new(key)` | `WithoutOverlapping` | One job per key at a time, across all workers |
| `RateLimited::new(name, limit)` | `RateLimited` | At most `n` jobs per span; the rest wait |
| `ThrottlesExceptions::new(n, decay)` | `ThrottlesExceptions` | After `n` errors, stop calling the failing service for a while |
| `Skip::when(cond)` / `Skip::unless(cond)` | `Skip` | Delete the job instead of running it |
| `FailOnException::new().on::<E>()` | `FailOnException` | Fail for good on errors a retry can't fix |
| `Funnel::new(key, n)` | `Redis::funnel()->limit(n)` | At most `n` of these jobs running at once ([#1458](https://github.com/laravel/rust-framework/issues/1458)) |

## Install

```sh
cargo add laravel-job-middleware
```

No provider, no config. The middleware use your app's [cache](https://github.com/laravel/rust-framework/blob/0.x/docs/cache.md)
(locks and rate limits), so with more than one worker set `CACHE_STORE=database` or `redis`.

## Use

```rust
use laravel::prelude::*;
use laravel::queue::{IntoMiddleware, Queueable, job};
use laravel::rate_limit::Limit;
use laravel_job_middleware::{RateLimited, ThrottlesExceptions, WithoutOverlapping};

#[derive(Queueable)]
pub struct SyncInvoices {
    pub account_id: i64,
}

#[job(retry_for = 1.hours(), max_errors = 5)]
impl SyncInvoices {
    fn middleware(&self) -> impl IntoMiddleware {
        (
            WithoutOverlapping::new(self.account_id).release_after(10.seconds()),
            RateLimited::new("stripe", Limit::per_second(20)),
            ThrottlesExceptions::new(10, 5.minutes()).by("stripe"),
        )
    }

    async fn handle(self) -> laravel::Result<()> {
        // Call Stripe...
        Ok(())
    }
}
```

Middleware run in the order listed: the first wraps the rest.

> Releases count as tries. Jobs that may be released often should use `retry_for` (and
> `max_errors`) instead of `tries`, as the Laravel Rust queue guide says.

### WithoutOverlapping

```rust
WithoutOverlapping::new(self.user_id)
    .release_after(30.seconds())   // when the lock is taken (default: release now)
    .expire_after(10.minutes())    // lock TTL, so a dead worker can't hold it (default: 1 day)
    .shared()                      // share the lock with other job types using this key
    .store("redis")                // a named cache store
// .dont_release()                 // delete instead of releasing
WithoutOverlapping::for_job()      // one lock for every dispatch of the job type
```

The lock is released however the attempt ends: success, error, release or panic.

### RateLimited

```rust
RateLimited::new("backups", Limit::per_hour(500)).by(self.user_id)
// .dont_release()               // delete jobs over the limit
// .release_padding(1.seconds()) // wait this long past the limit (default 3 s, as PHP)
```

Core already releases a job whose `handle` returns `TooManyAttempts`. This middleware counts
before `handle` runs, keys the limit per value, and can delete instead.

### ThrottlesExceptions

```rust
ThrottlesExceptions::new(10, 5.minutes())   // open after 10 errors in 5 minutes
    .by("stripe")                            // share one throttle between job types
    .backoff(1.minutes())                    // release this long after each error
    .when(|e| e.to_string().contains("timeout"))  // only throttle these
    .delete_when(|e| e.is::<NotFound>())          // delete on these
    .report()                                     // report throttled errors
```

While closed, an error is counted and the job released (not failed). Once open, jobs are released
without running until the window passes. A success clears the count.

### Skip and FailOnException

```rust
(Skip::when(self.order.cancelled), Skip::unless(self.user.subscribed))
FailOnException::new().on::<AccountClosed>().when(|e| e.to_string().contains("card_declined"))
```

### Funnel

```rust
#[job(queue = "bulk", retry_for = 1.days())]
impl SendBulkMail {
    fn middleware(&self) -> impl IntoMiddleware {
        Funnel::new("bulk-mail", 1).release_after(10.seconds())
    }
    // ...
}
```

One worker with `--queue=default,bulk --concurrency=4` then never spends more than one slot on
`bulk`. Each slot is a cache lock, so it works on any store with locks.

## Testing

The middleware run in `app.job(..)` test attempts like on a worker:

```rust
app.job(SyncInvoices { account_id: 7 }).await.assert_released_after(10.seconds());
```

`WithoutOverlapping::lock_name`, `Funnel::slot_name`, `RateLimited::limit_key` and
`ThrottlesExceptions::limit_key` give the keys, so a test can hold a lock first.

## Compatibility

| laravel-job-middleware | Laravel Rust | MSRV |
|---|---|---|
| 0.1 | 0.5 | 1.99 |

Not affiliated with Laravel. MIT licence.
