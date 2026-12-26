# XVP codec module

This worker module uses [FFmpeg 9.0.3](https://ffmpeg.org/releases/ffmpeg-9.0.3.tar.xz)
under the GNU Lesser General Public License, version 2.1 or later. The C wrapper is
available on the same terms. The FFmpeg source is unmodified. The build disables
GPL, nonfree components, automatic dependency discovery and network protocols.
The full worker statically links [dav1d 1.5.4](https://code.videolan.org/videolan/dav1d)
for software AV1, using the same pinned source as the native players.

The build writes the FFmpeg source archive, wrapper bundle and license to
`packages/xvp-web/public/codecs/`. The deployed codec notice links to `ffmpeg-9.0.3.tar.xz`,
`source.tar.gz` and `license.txt` beside the worker. Preserve all three files
in deployments, along with `dav1d-1.5.4.tar.xz` and `dav1d.txt`. The module for rare
formats adds `extra.txt`, `libgme-0.6.6.tar.gz` and `codec2-1.2.0.tar.gz`. The AV2 module
adds `av2.txt`. The SDK and build cache stay local.

To rebuild or relink, extract source.tar.gz into an empty directory, make a
`.tools` directory and place the upstream archives in it. The build downloads any that
are missing and checks each one against its pinned SHA-256. Run
`bash script/build-codecs.sh` with Bash, Node, Python 3, Git, curl, shasum, tar,
GNU Make, CMake, Meson, Ninja, pkg-config and a native C compiler available. Supply Emscripten 7.0.5 on PATH or
the build will install the pinned SDK in `.tools/emsdk`. The build produces four pairs under
`packages/xvp-web/public/codecs/`. Replace each JavaScript file with its matching WASM file.

- `reader.mjs` and `reader.wasm` use the same configuration with all decoders
  disabled. The browser uses them for inspection and WebCodecs packet input.
- `ffmpeg.mjs` and `ffmpeg.wasm` include the software decoders. They handle
  live input and formats that need decoding during inspection. A separate
  file worker uses the PGS, DVD or DVB decoder only when a bitmap subtitle
  track is selected. Each display set is limited to 32 rectangles and 8 MiB
  of geometry and RGBA data. ASS and SSA track headers are capped at
  256 KiB. Opting into embedded fonts allows up to four font attachments
  with limits of 2 MiB each and 4 MiB total. The MP4 muxer
  repackages transport segments for Media Source without re-encoding.
- `extra.mjs` and `extra.wasm` include every other LGPL decoder and reader of FFmpeg,
  with [libopenmpt](https://lib.openmpt.org/) for tracker music,
  [libgme](https://github.com/libgme/game-music-emu) for game music,
  [codec2](https://github.com/drowe67/codec2) for speech,
  [uavs3d](https://github.com/uavs3/uavs3d) for AVS3 and
  [TinySoundFont](https://github.com/schellingb/TinySoundFont) for MIDI. They load only
  when the other two modules cannot read a file or one of its tracks.
- `av2.mjs` and `av2.wasm` include the [AV2 reference decoder](https://github.com/AOMediaCodec/avm)
  and the MP4 and Matroska readers. They load only for AV2.

The [Meson cross file](wasm.ini) builds both dav1d bit depths. The [compiler
wrapper](single-thread.sh) keeps the browser worker independent of shared
memory and a pthread pool. FFmpeg opens decoders with one thread. The packet
reader never links dav1d.

To use modified FFmpeg sources extract the verified archive in .tools, edit
.tools/ffmpeg-9.0.3, and use a clean build directory and output directory.
