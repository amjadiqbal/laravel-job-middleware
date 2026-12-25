#!/usr/bin/env bash
# Install the packaged crate (exactly what `cargo package` ships) into a fresh laravel/rust
# skeleton app, plus one test from this folder.
# Usage: ci/consumer/setup.sh <unpacked-crate-dir> <app-dir> [extra laravel-rust feature]
set -euo pipefail
crate_dir=$(cd "$1" && pwd)
app_dir=$2
extra_feature=${3:-}
here=$(cd "$(dirname "$0")" && pwd)

git clone --depth 1 --branch 0.x https://github.com/laravel/rust "$app_dir"
cd "$app_dir"

cat >> Cargo.toml <<TOML

[dependencies.laravel-job-middleware]
path = "$crate_dir"

[dev-dependencies.tokio]
version = "1"
features = ["macros", "rt-multi-thread"]
TOML

if [ -n "$extra_feature" ]; then
  python3 - "$extra_feature" <<'PY'
import pathlib, sys
p = pathlib.Path("Cargo.toml"); s = p.read_text()
s = s.replace('features = ["database-postgres"', f'features = ["{sys.argv[1]}", "database-postgres"', 1)
p.write_text(s)
PY
fi

cp "$here/middleware_test.rs" tests/job_middleware.rs
grep -n "laravel-job-middleware" Cargo.toml
