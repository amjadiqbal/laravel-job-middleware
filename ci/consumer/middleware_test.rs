// A fresh laravel/rust app's test of the packaged crate, on the skeleton's own `database` cache
// store (its migrations create `cache` and `cache_locks`).
use laravel::cache;
use laravel::queue::{IntoMiddleware, Job, Queueable, job};
use laravel::rate_limit::Limit;
use laravel::testing::prelude::*;
use laravel::time::ToSpan;
use laravel_job_middleware::{RateLimited, WithoutOverlapping};

#[derive(Queueable)]
pub struct ImportFeed {
    pub feed: i64,
}

#[job(retry_for = 1.hours())]
impl ImportFeed {
    fn middleware(&self) -> impl IntoMiddleware {
        (
            WithoutOverlapping::new(self.feed).release_after(15.seconds()),
            RateLimited::new("feeds", Limit::per_minute(2)),
        )
    }

    async fn handle(self) -> laravel::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn a_fresh_app_runs_the_middleware_on_its_database_cache() -> laravel::Result<()> {
    let app = app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("CACHE_STORE", "database")])
        .create();
    app.scope(async || {
        laravel::db::migrate().await?;
        Ok::<_, laravel::Error>(())
    })
    .await?;

    app.job(ImportFeed { feed: 1 }).await.assert_succeeded();

    let name = WithoutOverlapping::new(2).lock_name(<ImportFeed as Job>::NAME);
    app.scope(async || {
        assert!(cache::lock(&name, 1.minutes())?.acquire().await?);
        Ok::<_, laravel::Error>(())
    })
    .await?;
    app.job(ImportFeed { feed: 2 }).await.assert_released_after(15.seconds());

    app.job(ImportFeed { feed: 3 }).await.assert_succeeded();
    app.job(ImportFeed { feed: 4 }).await.assert_released();
    Ok(())
}
