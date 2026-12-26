#!/usr/bin/env bash
# Test Rust crates, and fail if the tests run less of one than script/coverage.txt asks for.
# It takes the same words as `cargo test`, and needs cargo-llvm-cov and cargo-nextest:
#   bash script/coverage.sh --workspace
#   bash script/coverage.sh -p xvp-native -p xvp-android -p xvp-android-library -p xvp-apple
# Name the crates that build on yours as well, because their tests count for it.
set -euo pipefail

list=script/coverage.txt
asked=" $* "
has() { [[ $asked == *' --workspace '* || $asked == *" $1 "* ]]; }

counted=()
while read -r crate _; do
  if has "$crate"; then counted+=(-p "$crate"); fi
done < <(grep -v '^#' "$list")
if ((${#counted[@]} == 0)); then
  exec cargo test --locked "$@"
fi

# Counting makes the sound decoders many times slower, so their tests run without it.
if has xvp-sound; then cargo test --locked -p xvp-sound; fi
others=()
for word in "$@"; do
  case $word in
    --workspace) others+=(--workspace --exclude xvp-sound) ;;
    -p | xvp-sound) ;;
    *) others+=(-p "$word") ;;
  esac
done

# The processes share a few files. One for each would fill gigabytes.
export LLVM_PROFILE_FILE_NAME=xvp-%8m.profraw
eval "$(cargo llvm-cov show-env --sh)"
# The report counts each test program that it finds, also those of an earlier build.
cargo llvm-cov clean --workspace
# This gives each test a process. The threads of a single one would wait for each other's counters.
cargo nextest run --locked --no-tests pass "${others[@]}"
# It leaves out the examples in the documentation.
if has xvp-core; then cargo test --locked --doc -p xvp-core; fi

# The tests of these files do nothing on a computer without FFmpeg 9.
without=(--ignore-filename-regex 'xvp-android/src/ffmpeg')
mkdir -p coverage
cargo llvm-cov report "${counted[@]}" "${without[@]}" --lcov --output-path coverage/rust.lcov
fewer=()
while read -r crate least; do
  if ! has "$crate"; then continue; fi
  echo "$crate, where the tests have to run $least% of the lines:"
  cargo llvm-cov report -p "$crate" "${without[@]}" --summary-only --fail-under-lines "$least" \
    | awk 'END { print "  " $10 " of " $8 " lines, without " $9 }' || fewer+=("$crate")
done < <(grep -v '^#' "$list")
if ((${#fewer[@]})); then
  echo "The tests run less than before of ${fewer[*]}. Test what you added, or say in the pull" >&2
  echo "request why not, and lower the number in $list. In coverage/rust.lcov, the lines" >&2
  echo 'that end in ",0" are those that no test runs.' >&2
  exit 1
fi
