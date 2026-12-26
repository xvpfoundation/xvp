# XVP for the web

This page opens local files, URLs and playlists in the [`<xvp-player>`](../../packages/xvp-web/docs/xvp-player.md) of the web SDK, and shows what the engine does meanwhile. Files selected on the device stay in the browser.

## Run locally

Install the [web build prerequisites](../../docs/development.md#web-build). From the repository root, run

```sh
npm ci
npm run dev -- --host 127.0.0.1 --port 5173 --strictPort
```

Open [the player](http://127.0.0.1:5173/). Press **U** to open a URL or drop a video on the player. The bundled [Night Signal](../../samples/showcase/README.md) film has two audio mixes, English and Arabic subtitles and five chapters.

The controls belong to the SDK, and [its guide](../../packages/xvp-web/docs/xvp-player.md#what-viewers-can-do) lists the gestures and keys. This page adds the library, the details of the source and the tools: tracks with their codecs, single pictures and the numbers of the engine.

## Build and test

```sh
npm run build
npm run test:browser -- showcase.spec.mjs
```

The build writes the player to `dist/`. The Chrome checks cover track selection, captions, keyboard focus and compact layouts. Use [the lab](../../lab/README.md) to reproduce playback problems with controlled streams.

The web player and the npm package have separate builds. Use `npm run pack:web` for the SDK. Review the [codec distribution checklist](../../codecs/DISTRIBUTION.md) before deploying the player.
