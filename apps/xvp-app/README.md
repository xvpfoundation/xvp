# xvp.app

An empty page that plays the files you drop on it. It opens videos, songs, folders and subtitles, and sends nothing anywhere. Links and streams stay out on purpose, so that it remains simple.

```sh
npx vite apps/xvp-app --port 5174 --strictPort
```

Run `npm run dev` once before, which prepares the engine and the decoders.

- `app.ts` is the page and the drag. It is small, so the page shows at once, and loads the rest while people reach for a file.
- `files.ts` decides which of the dropped files play, and which subtitles belong to them.

The player is the [`<xvp-player>`](../../packages/xvp-web/docs/xvp-player.md) of the web SDK.

## Deployment

The Worker `xvp-app` serves [xvp.app](https://xvp.app/). Workers Builds deploys every push to `main` that changes a watched path. These are its settings in the Cloudflare dashboard.

| Setting        | Value                                                                                                                                                                                                              |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Repository     | `xvpfoundation/xvp`, branch `main`, without preview builds                                                                                                                                                         |
| Root directory | `apps/xvp-app`                                                                                                                                                                                                     |
| Build command  | `bash build-cloudflare.sh`                                                                                                                                                                                         |
| Deploy command | `npx --yes cf@1.4.0 deploy dist`                                                                                                                                                                                   |
| Watch paths    | `apps/xvp-app/*`, `apps/web/*`, `apps/site/src/fonts/*`, `packages/xvp-web/*`, `crates/xvp-core/*`, `crates/xvp-sound/*`, `crates/xvp-picture/*`, `crates/xvp-web*`, `codecs/*`, `Cargo.lock`, `package-lock.json` |
| API token      | The one of `xvp-foundation`                                                                                                                                                                                        |

The build compiles the engine from the same commit. The decoders take too long to compile there, so [`fetch-codecs.sh`](../../script/fetch-codecs.sh) downloads them from the published SDK and checks their digests. A change in `codecs/` stops the build until `codecs/published.txt` names the new recipe, and a new decoder has to be published first.

`cloudflare.config.ts` holds the address, and `headers.txt` the security and cache rules. A DNS record and a redirect rule in the dashboard send `www.xvp.app` to `xvp.app`.
