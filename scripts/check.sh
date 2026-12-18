#!/bin/bash

set -euo pipefail

cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
