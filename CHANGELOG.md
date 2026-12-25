# Changelog

## 0.1.0 — 2026-12-25

First release, for Laravel Rust 0.5.

- `WithoutOverlapping`: one job per key at a time on a cache lock; `release_after`, `dont_release`, `expire_after`, `shared`, `store`, `for_job`.
- `RateLimited`: a named `Limit`, per key with `by`; release past the limit (plus 3 s) or `dont_release`.
- `ThrottlesExceptions`: open after `n` errors within `decay`; `by`, `backoff`, `when`, `delete_when`, `report`, `report_when`.
- `Skip::when` / `Skip::unless`, and `FailOnException` (`on::<E>()`, `when`, `always`).
- `Funnel`: at most `n` jobs per key at once (laravel/rust-framework#1458).
