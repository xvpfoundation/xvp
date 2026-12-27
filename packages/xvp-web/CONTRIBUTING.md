# Web SDK

The package has two entries. `src/sdk.ts` is the engine without controls, and `src/session.ts` implements it. `src/ui/player.ts` is the finished player `<xvp-player>`. Everything else in `src/` is private. The Rust side is in `crates/xvp-web`, and in `crates/xvp-web-files`, `crates/xvp-web-decoders` and `crates/xvp-web-downloads` for modules that a page loads only when it needs them. The [source guide](src/README.md) describes the modules.

- `src/ui` uses the engine as any other page does, through the interface of `sdk.ts`. If a control needs more, add it there, so that people with controls of their own have it too. It imports only types and loads the engine when a title opens.
- `apps/web` imports the SDK as `xvp-web`. It cannot reach private modules.
- After a public change, update the [guides](README.md#more) and `tests/compat/web-0.1.0.d.ts`. Interfaces may change before 1.0.
- XVP must work without FFmpeg. Do not make the engine depend on it.
- After a Rust change, run `npm run build` before you test in a browser. The browser tests serve `dist/`.

Check with `npm run check -- web`. It ends with two browser suites. `npm run test:browser` runs all of them, and needs Chrome and port 5183.
