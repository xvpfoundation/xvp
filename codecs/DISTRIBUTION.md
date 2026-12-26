# Distributing the web player and SDK

This inventory covers the browser build at the versions below. Review it again
when changing dependencies, enabling codecs or adding native packages.

| Component                       | Build resources                                                                                                                      | Distribution checks                              |
| ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------ |
| FFmpeg 9.0.3 and the XVP worker | [Build](../script/build-codecs.sh), [configuration](configure.sh), [linker](link.sh), [source and relinking instructions](README.md) | Repeat the clean rebuild below for each release. |
| dav1d 1.5.4                     | [Cross build](wasm.ini), archive and copyright notice in the worker assets                                                           | Verify the notice and archive in the deployment. |
| lucide 1.91.0                   | ISC and MIT notices in `node_modules/lucide/LICENSE`                                                                                 | Check both notices in the deployed player.       |

## Rebuild the worker

The [documented build](README.md) produces two module pairs from the same
source. The reader disables all decoders. The full build enables software
decoding, conversion and MP4 remuxing. Both use the same host I/O bridge. A release
verification must compare both pairs with an independent rebuild and play
a native file, a software file and a live stream with the rebuilt modules.

Run `node --test lab/web/relink.test.mjs` after the build to check the
portable archive, normalized timestamps and rejection of a damaged cached
module. The build compares `build.txt` against a fixed list of shipped files
before reusing them. This detects accidental edits. It cannot authenticate
a replaced manifest or establish the provenance of a compiler cache.

For an independent check, set `rebuild` to an empty directory on a volume
with space for the toolchain. From the repository root run

```sh
out=packages/xvp-web/public/codecs
mkdir "$rebuild/.tools"
tar -xzf "$out/source.tar.gz" -C "$rebuild"
cp "$out/"*.tar.xz "$rebuild/.tools/"
(cd "$rebuild" && bash script/build-codecs.sh)
diff -qr "$out" "$rebuild/$out"
```

Record the compiler, Python and zlib versions when comparing builds.
Preserve any differences for review, including notices and the relinking
archive. Use a clean source extraction and build directory for releases.

## Check a local SDK archive

Use Python 3.11 or later and the repository Rust environment. Run after
installing locked dependencies and generating the lab fixtures. Retain the
staging tree from this exact build. Use a fresh directory for each candidate.
This example rebuilds the two modules using only the sources from the local
archive and an existing toolchain.

```sh
set -e
. script/rust-env.sh
export XVP_PACK_DIR="$(mktemp -d)"
npm run pack:web
archive=$(find "$XVP_PACK_DIR" -name 'xvp-web-*.tgz')
python3 script/test-web-package.py "$archive"
rebuild=$(mktemp -d)
mkdir "$rebuild/.tools"
tar -xzf "$archive" -C "$rebuild"
tar -xzf "$rebuild/package/codecs/source.tar.gz" -C "$rebuild"
cp "$rebuild/package/codecs/"*.tar.xz "$rebuild/.tools/"
(cd "$rebuild" && bash script/build-codecs.sh)
python3 script/check-web-package.py "$archive" --rebuild "$rebuild" > "$XVP_PACK_DIR/receipt.json"
out="$rebuild/packages/xvp-web/public/codecs"
cp "$out/"*.wasm "$out/"*.mjs "$rebuild/package/assets/"
mkdir "$rebuild/consumer"
(cd "$rebuild" && COPYFILE_DISABLE=1 tar -czf "consumer/$(basename "$archive")" package)
XVP_PACK_DIR="$rebuild/consumer" XVP_BROWSER=chrome node packages/xvp-web/tests/test-package.mjs
```

Only unpack and build trusted local sources. The JSON report records the
archive hash, every file digest, both lockfile digests and the Cargo
registry checksums for the reachable WASM graph including build tools.
It verifies the exact concatenated Rust notices, relinking sources, pinned
FFmpeg and dav1d inputs and matching staged modules. With `--rebuild` it
also compares both module pairs and checks both generated FFmpeg
configurations. Record the revision, build environment and test output
alongside it. The receipt is unsigned and assumes a trusted checkout and
dependency cache. Compare two independent builds with `cmp` on both the
archives and receipts.

The player additionally ships Lucide. Its full license file precedes the
Rust notices in `THIRD-PARTY-NOTICES.txt`. The SDK notice page links
directly to `RUST-NOTICES.txt`. The lab checks the player link over HTTP
and the consumer checks the package links after an offline installation.

## Checks before release

1. Build with the locked dependencies. Compare the shipped assets against the JS
   and Rust dependency trees, including code embedded in prebuilt bundles.
   Collect licenses and notices for the final set of components.
2. Check that the generated FFmpeg `config.h` for each worker module sets
   `CONFIG_GPL`, `CONFIG_NONFREE`, `CONFIG_VERSION3` and `CONFIG_NETWORK` to zero.
3. Test the links in [the codec notice](../packages/xvp-web/public/codec-notice.html) from the
   actual deployment, including license, upstream source and relinking package.
   Check the terms of distribution against [FFmpeg's licensing guidance](https://ffmpeg.org/legal.html).
4. Check the rights to distribute the enabled codecs in the intended markets and distribution channels.
