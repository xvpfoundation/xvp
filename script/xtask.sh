#!/bin/sh
# Bootstrap the optional repository-local toolchain for npm entry points.
set -eu
. script/rust-env.sh
exec cargo xtask "$@"
