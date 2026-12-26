#!/bin/sh
# Put the finished tools of script/coverage.sh for x86-64 Linux beside Cargo, which saves compiling
# them on GitHub.
set -eu
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
install() {
  curl -fsSL --retry 3 -o "$work/$1.tar.gz" "https://github.com/$2/$1-x86_64-unknown-linux-musl.tar.gz"
  echo "$3  $work/$1.tar.gz" | sha256sum --check
  tar -xzf "$work/$1.tar.gz" -C "$HOME/.cargo/bin"
}
install cargo-llvm-cov taiki-e/cargo-llvm-cov/releases/download/v0.9.4 \
  bbb821cd0a04d712d80a667724b86139373fdf534e51cdbf158ece6d90613267
install cargo-nextest-0.9.154 nextest-rs/nextest/releases/download/cargo-nextest-0.9.154 \
  20e8811cceb5e48aadaec635b5f8429933d358ab701891f2eebb31a8e1c080a1
rustup component add llvm-tools
