#![allow(missing_docs)]
//! Every middleware, run through real job attempts (`app.job(..)`) in a Laravel Rust test
//! application with the `memory` cache store.

use std::sync::atomic::{AtomicU32, Ordering};

use laravel::cache;
use laravel::queue::{IntoMiddleware, Job, Queueable, job};
use laravel::rate_limit::Limit;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_job_middleware::{
    FailOnException, Funnel, RateLimited, Skip, ThrottlesExceptions, WithoutOverlapping,
};

fn app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("CACHE_STORE", "memory")])
        .create()
}

#[derive(Debug)]
pub struct AccountClosed;

impl std::fmt::Display for AccountClosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("account closed")
    }
}
impl std::error::Error for AccountClosed {}

// ---------------------------------------------------------------- WithoutOverlapping

#[derive(Queueable)]
pub struct Overlapping {
    pub key: i64,
    pub shared: bool,
    pub release: bool,
}

#[job]
impl Overlapping {
    fn middleware(&self) -> impl IntoMiddleware {
        let m = WithoutOverlapping::new(self.key).release_after(30.seconds());
        let m = if self.shared { m.shared() } else { m };
        if self.release { m } else { m.dont_release() }
    }

    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

#[laravel::test(app = app)]
async fn without_overlapping_runs_and_frees_the_lock(app: Application) -> laravel::Result<()> {
    let job = || Overlapping {
        key: 1,
        shared: false,
        release: true,
    };
    app.job(job()).await.assert_succeeded();
    // The lock was released, so the next one runs too.
    app.job(job()).await.assert_succeeded();

    let name = WithoutOverlapping::new(1).lock_name(<Overlapping as Job>::NAME);
    assert!(name.ends_with(":1"));
    app.scope(async || {
        assert!(
            cache::lock(&name, 1.minutes())?.acquire().await?,
            "lock is free again"
        );
        Ok::<_, laravel::Error>(())
    })
    .await?;
    Ok(())
}

#[laravel::test(app = app)]
async fn without_overlapping_releases_or_deletes_when_taken(
    app: Application,
) -> laravel::Result<()> {
    let name = WithoutOverlapping::new(2).lock_name(<Overlapping as Job>::NAME);
    let held = app
        .scope(async || {
            let lock = cache::lock(&name, 1.minutes())?;
            assert!(lock.acquire().await?);
            Ok::<_, laravel::Error>(lock.owner().to_owned())
        })
        .await?;
    assert!(!held.is_empty());

    app.job(Overlapping {
        key: 2,
        shared: false,
        release: true,
    })
    .await
    .assert_released_after(30.seconds());
    app.job(Overlapping {
        key: 2,
        shared: false,
        release: false,
    })
    .await
    .assert_deleted();
    // Another key isn't blocked.
    app.job(Overlapping {
        key: 3,
        shared: false,
        release: true,
    })
    .await
    .assert_succeeded();
    Ok(())
}

#[laravel::test(app = app)]
async fn shared_overlap_lock_ignores_the_job_type(app: Application) -> laravel::Result<()> {
    let name = WithoutOverlapping::new(4).shared().lock_name("anything");
    assert_eq!(name, "laravel-job-middleware:overlap:4");
    app.scope(async || {
        assert!(cache::lock(&name, 1.minutes())?.acquire().await?);
        Ok::<_, laravel::Error>(())
    })
    .await?;
    app.job(Overlapping {
        key: 4,
        shared: true,
        release: true,
    })
    .await
    .assert_released();
    Ok(())
}

// ---------------------------------------------------------------- Funnel

#[derive(Queueable)]
pub struct Funneled {
    pub key: String,
}

#[job]
impl Funneled {
    fn middleware(&self) -> impl IntoMiddleware {
        Funnel::new(&self.key, 2).release_after(7.seconds())
    }

    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

#[laravel::test(app = app)]
async fn funnel_uses_any_free_slot_and_releases_when_full(app: Application) -> laravel::Result<()> {
    let funnel = Funnel::new("bulk", 2);
    app.scope(async || {
        assert!(
            cache::lock(&funnel.slot_name(0), 1.minutes())?
                .acquire()
                .await?
        );
        Ok::<_, laravel::Error>(())
    })
    .await?;
    // Slot 1 is free.
    app.job(Funneled { key: "bulk".into() })
        .await
        .assert_succeeded();

    app.scope(async || {
        assert!(
            cache::lock(&funnel.slot_name(1), 1.minutes())?
                .acquire()
                .await?
        );
        Ok::<_, laravel::Error>(())
    })
    .await?;
    app.job(Funneled { key: "bulk".into() })
        .await
        .assert_released_after(7.seconds());
    // A different funnel is untouched.
    app.job(Funneled {
        key: "other".into(),
    })
    .await
    .assert_succeeded();
    Ok(())
}

// ---------------------------------------------------------------- RateLimited

#[derive(Queueable)]
pub struct Limited {
    pub user: i64,
    pub release: bool,
}

#[job]
impl Limited {
    fn middleware(&self) -> impl IntoMiddleware {
        let m = RateLimited::new("backups", Limit::per_minute(2)).by(self.user);
        if self.release { m } else { m.dont_release() }
    }

    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

#[laravel::test(app = app)]
async fn rate_limited_releases_over_the_limit_per_key(app: Application) -> laravel::Result<()> {
    app.job(Limited {
        user: 1,
        release: true,
    })
    .await
    .assert_succeeded();
    app.job(Limited {
        user: 1,
        release: true,
    })
    .await
    .assert_succeeded();
    app.job(Limited {
        user: 1,
        release: true,
    })
    .await
    .assert_released();
    app.job(Limited {
        user: 1,
        release: false,
    })
    .await
    .assert_deleted();
    // User 2 has its own count.
    app.job(Limited {
        user: 2,
        release: true,
    })
    .await
    .assert_succeeded();
    assert_eq!(
        RateLimited::new("backups", Limit::per_minute(2))
            .by(1)
            .limit_key(),
        "laravel-job-middleware:rate:backups:1"
    );
    Ok(())
}

// ---------------------------------------------------------------- ThrottlesExceptions

static CALLS: AtomicU32 = AtomicU32::new(0);

#[derive(Queueable)]
pub struct Flaky {
    pub fail: bool,
    pub key: String,
}

#[job]
impl Flaky {
    fn middleware(&self) -> impl IntoMiddleware {
        ThrottlesExceptions::new(2, 1.minutes())
            .by(&self.key)
            .backoff(10.seconds())
            .when(|error| !error.is::<AccountClosed>())
    }

    async fn handle(self) -> laravel::Result<()> {
        CALLS.fetch_add(1, Ordering::SeqCst);
        if self.fail {
            return Err(laravel::Error::msg("timeout"));
        }
        Ok(())
    }
}

#[laravel::test(app = app)]
async fn throttles_exceptions_backs_off_then_stops_calling(
    app: Application,
) -> laravel::Result<()> {
    let flaky = || Flaky {
        fail: true,
        key: "stripe".into(),
    };
    let before = CALLS.load(Ordering::SeqCst);
    app.job(flaky()).await.assert_released_after(10.seconds());
    app.job(flaky()).await.assert_released_after(10.seconds());
    assert_eq!(CALLS.load(Ordering::SeqCst) - before, 2);

    // Two errors within a minute: the throttle is open, and handle isn't called.
    app.job(flaky()).await.assert_released();
    app.job(Flaky {
        fail: false,
        key: "stripe".into(),
    })
    .await
    .assert_released();
    assert_eq!(CALLS.load(Ordering::SeqCst) - before, 2);

    // Another key is closed, and a success clears its count.
    app.job(Flaky {
        fail: true,
        key: "mailgun".into(),
    })
    .await
    .assert_released_after(10.seconds());
    app.job(Flaky {
        fail: false,
        key: "mailgun".into(),
    })
    .await
    .assert_succeeded();
    app.job(Flaky {
        fail: true,
        key: "mailgun".into(),
    })
    .await
    .assert_released_after(10.seconds());
    app.job(Flaky {
        fail: true,
        key: "mailgun".into(),
    })
    .await
    .assert_released_after(10.seconds());
    Ok(())
}

#[derive(Queueable)]
pub struct Closed;

#[job]
impl Closed {
    fn middleware(&self) -> impl IntoMiddleware {
        (
            ThrottlesExceptions::new(5, 1.minutes())
                .by("closed")
                .when(|error| !error.is::<AccountClosed>()),
            FailOnException::new().on::<AccountClosed>(),
        )
    }

    async fn handle(self) -> laravel::Result<()> {
        Err(AccountClosed.into())
    }
}

#[laravel::test(app = app)]
async fn errors_outside_when_and_fail_on_exception_fail_the_job(app: Application) {
    app.job(Closed).await.assert_failed_with::<AccountClosed>();
}

#[derive(Queueable)]
pub struct Gone;

#[job]
impl Gone {
    fn middleware(&self) -> impl IntoMiddleware {
        ThrottlesExceptions::new(5, 1.minutes())
            .by("gone")
            .delete_when(|error| error.to_string().contains("404"))
    }

    async fn handle(self) -> laravel::Result<()> {
        Err(laravel::Error::msg("upstream said 404"))
    }
}

#[laravel::test(app = app)]
async fn throttles_exceptions_deletes_on_delete_when(app: Application) {
    app.job(Gone).await.assert_deleted();
}

// ---------------------------------------------------------------- Skip and FailOnException

#[derive(Queueable)]
pub struct Skippable {
    pub cancelled: bool,
    pub paid: bool,
}

#[job]
impl Skippable {
    fn middleware(&self) -> impl IntoMiddleware {
        (Skip::when(self.cancelled), Skip::unless(self.paid))
    }

    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

#[laravel::test(app = app)]
async fn skip_deletes_the_job(app: Application) {
    app.job(Skippable {
        cancelled: true,
        paid: true,
    })
    .await
    .assert_deleted();
    app.job(Skippable {
        cancelled: false,
        paid: false,
    })
    .await
    .assert_deleted();
    app.job(Skippable {
        cancelled: false,
        paid: true,
    })
    .await
    .assert_succeeded();
}

#[derive(Queueable)]
pub struct Charge {
    pub message: String,
}

#[job]
impl Charge {
    fn middleware(&self) -> impl IntoMiddleware {
        FailOnException::new().when(|error| error.to_string().contains("card_declined"))
    }

    async fn handle(self) -> laravel::Result<()> {
        if self.message.is_empty() {
            Ok(())
        } else {
            Err(laravel::Error::msg(self.message))
        }
    }
}

#[laravel::test(app = app)]
async fn fail_on_exception_fails_matching_errors(app: Application) {
    app.job(Charge {
        message: "card_declined".into(),
    })
    .await
    .assert_failed();
    app.job(Charge {
        message: "timeout".into(),
    })
    .await
    .assert_failed();
    app.job(Charge {
        message: String::new(),
    })
    .await
    .assert_succeeded();
    assert!(
        FailOnException::new()
            .always()
            .matches(&laravel::Error::msg("x"))
    );
    assert!(!FailOnException::new().matches(&laravel::Error::msg("x")));
}
