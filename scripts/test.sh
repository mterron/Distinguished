#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
printf '\e[1;4mTesting backend\e[0m\n'
cargo test --manifest-path backend/Cargo.toml
printf '\e[1;4mTesting TUI\e[0m\n'
cargo test --manifest-path tui/Cargo.toml
printf '\e[1;4mTesting GUI\e[0m\n'
cd GUI/
swift test
cd -