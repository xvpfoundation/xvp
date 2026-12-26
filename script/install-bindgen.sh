#!/bin/sh
# Put the finished wasm-bindgen for x86-64 Linux beside Cargo, which saves compiling it on GitHub.
set -eu
version=0.2.130
digest=9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f
name=wasm-bindgen-$version-x86_64-unknown-linux-musl
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL --retry 3 -o "$work/$name.tar.gz" \
  "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/$name.tar.gz"
echo "$digest  $work/$name.tar.gz" | sha256sum --check
tar -xzf "$work/$name.tar.gz" --strip-components=1 -C "$HOME/.cargo/bin" "$name/wasm-bindgen"
