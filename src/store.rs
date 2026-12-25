//! Locks on the default cache store, or on a named one.

use laravel::cache::{self, Lock};
use laravel::time::ExactDuration;

/// A lock named `name` for `ttl` on `store`, or on the default store when `store` is `None`.
pub(crate) fn lock(store: Option<&str>, name: &str, ttl: ExactDuration) -> laravel::Result<Lock> {
    match store {
        Some(store) => Ok(cache::store(store)?.lock(name, ttl)),
        None => cache::lock(name, ttl),
    }
}
