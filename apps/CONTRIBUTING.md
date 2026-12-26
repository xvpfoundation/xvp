# Players

One example player for each platform. They show what the SDKs can do, and prove that the public API is enough.

- Use only the public API: `xvp-web`, the Swift module `XVP`, or the Android library. If a player needs more, add it to the SDK and document it.
- `apps/web`: `index.html` holds the SDK's `<xvp-player>` and the tools around it. `main.ts` opens sources in it and shows what the engine does, and `tracks.ts` has selectors that only a test needs. The controls themselves are in `packages/xvp-web/src/ui`.
- `apps/xvp-app` is the public player at xvp.app, with a [guide of its own](xvp-app/README.md). It opens only files, on purpose. `apps/web` has everything else and serves as the test page.
- `apps/web`, `apps/xvp-app` and the website show the same `<xvp-player>`. Look at all three after you change it, with a mouse and on a touch screen.
- `apps/android` is the module `:player` of the Gradle project in `packages/xvp-android`: one activity in Compose for phones, tablets, foldables and TVs. Look at it on Android 8 and on the newest version, with a finger and with arrow keys.
- `apps/site` is the website, with a [guide of its own](site/CONTRIBUTING.md).

Check with `npm run check -- web`, `apple` or `android`. The Apple check builds the macOS player. For the others, run `cargo xtask ios-check` and `cargo xtask tvos-check`.
