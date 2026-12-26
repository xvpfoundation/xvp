#!/bin/sh
set -eu
. script/rust-env.sh
exec cargo run --quiet --locked -p xvp-lab -- "$@"
