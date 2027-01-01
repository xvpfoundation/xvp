# XVP Foundation site

Run from `apps/site` with Node.js 24 or 26, npm, and FFmpeg with libx264.

```sh
npm ci
npm run dev
```

Open [the local Worker](http://127.0.0.1:8787/). It is the Worker as it goes online, built by `cf` with the Cloudflare Vite plugin. Run `npm run build` again after editing templates, scripts or styles. Run `npm test` with the local server running to check the numbers on the benchmark page against their CSV files, generated links, assets, release states, error handling and video seeking. The tests talk to `http://127.0.0.1:8787` unless `SITE_ORIGIN` names another local origin, such as a preview on a second port: `SITE_ORIGIN=http://127.0.0.1:8790 npm test`. `npm run check` builds the site and runs these tests on a local Worker of its own.

The homepage runs the managed XVP Web SDK from `../../dist-web`. Run `npm ci` and `npm run pack:web` at the repository root before the first site build and after SDK changes. See the [Web build requirements](../../docs/development.md#web-build). If the SDK is missing, the site build runs the pack command automatically. It copies the module, worker, WebAssembly, licenses and codec sources together. The homepage, platform examples and article load the engine from a directory under `/sdk/build/` named by the digest of the complete runtime. The build retains the previous runtime for tabs still waiting for their first play. Local builds take it from the previous output. Workers Builds reads `/sdk/runtime.json` from the published site and checks the retained files against the directory digest. Keep that manifest and both directories together when rolling back.

The site uses the gallery in `../../brand` and the sample video in `../../samples`. The first build caches 360p, 480p, 720p and 1080p MP4s, each with four audio mixes, two subtitle tracks and five chapters. The player starts with music and sea sounds. Open **Settings**, then **Sound**, and choose **English narration** or **السرد العربي** to hear the story. The build copies the two narration tracks from `samples/showcase/narrated.m4a` and uses the matching Arabic subtitle timing. The poster and the play button need no engine. Nothing of the video loads until somebody presses play.

The homepage player is `<xvp-player>`, the finished player of the SDK, used as on any other page. Its markup in `pages/home.mjs` has the poster, the sample in four sizes and the pictures for the timeline. `src/home.js` adds what belongs to this page: videos of the visitor, the line that times the first picture, and the dark page while a video plays. Change the controls themselves in `../../packages/xvp-web/src/ui`. The keys work while the player has the focus, so the page keeps its own scrolling keys.

Auto chooses a size of the sample by the height of the player and the pixels of the display. Where the browser reports them, Data Saver and 2G get 360p and 3G gets 480p. The visitor's own choice counts more. The SDK reads a file in parts as it needs them, so a jump loads only what follows. Another size goes on at the same position, with the same sound, subtitles and speed. Local videos use their own tracks and size.

The homepage passes files from the picker and drag-and-drop directly to the Web SDK as browser `File` objects. Keep local playback, metadata and thumbnails on the device. Run `node --test home.browser.mjs` with the local server running to test the demo in Chrome. The local-file test intercepts network traffic and rejects requests outside the SDK assets and site icon.

With the repository root dependencies installed and Google Chrome available, run `node --test guide.browser.mjs` from this directory while the site is running. It exercises the live and offline guide, including keyboard focus, layout widths, artwork selection and exported files.

## API reference

`npm run reference` at the repository root reads the public API of the SDKs, with its documentation, out of the code: the web one with the TypeScript compiler, the Apple one with the Swift compiler for all three platforms, and the Android one with Dokka. It writes `reference/<sdk>/<version>.json` for the version in `Cargo.toml`, and `lib/reference.mjs` turns each file into pages under `/docs/<sdk>/reference/<version>/`. Never edit these files. A release has the reference of its version, and that stays. After a release the code moves on, and the command writes nothing until the version is raised for the next one.

`/docs/<sdk>/reference/` and `/docs/<sdk>/reference/latest/<type>/` lead to the newest version. Older versions stay, link to the newest and tell search engines to leave them out. The checks of each SDK fail if something public has no documentation, or if the file of a released version changed. Between raising the version and the release, they also fail if the new file differs from the code.

## Markdown for coding agents

`lib/plain.mjs` turns the guides, the API reference, the formats and the features into Markdown, from the HTML of the finished page. Each lies beside its page as `index.md`. The Worker sends it for the address of the page when a request prefers `text/markdown` to HTML, and `llms.txt` lists it. A new kind of markup has to come out right there too, so run `plain.test.mjs` and read the page.

The skill for people who build with an SDK is `../../skills/xvp/SKILL.md`. The build puts it under `/.well-known/agent-skills/`, with [an index](https://github.com/cloudflare/agent-skills-discovery-rfc) for the tools that look there. It names the version and the calls that people need first, so change it together with the guides.

## Accessibility and mobile checks

With the local Worker running, use `node --test accessibility.browser.mjs` for Chrome. To repeat the suite in WebKit, install the matching browser once with `../../node_modules/.bin/playwright install webkit` and run `WEBKIT=1 node --test accessibility.browser.mjs`.

The suite discovers built pages, including both error routes. It checks landmarks and axe findings, mobile and landscape reflow, 200% text, wider text spacing, keyboard order, skip links, touch navigation, and the player and article menus. The axe checks use reduced motion so they sample settled colors. Run `node --test --test-concurrency=1 article.browser.mjs docs.browser.mjs guide.browser.mjs home.browser.mjs` for the deeper component tests.

For release testing, also check real devices with VoiceOver and TalkBack. Follow a section link, select a soundtrack and captions, copy a code sample, and open and dismiss a glossary definition. Listen for the new selection or status and check focus returns to a predictable place.

## Worker configuration

Preview [a missing page](http://127.0.0.1:8787/unknown-page/) and [the server error page](http://127.0.0.1:8787/500/) locally. Both return their HTTP error status. Static assets serve the generated 404. Page routes pass through the Worker so it can return a standalone 500 if the asset binding throws or returns HTTP 500. The build embeds its styles and logos in the Worker bundle.

Build from a checkout containing the shared sources before packaging the Worker. Only `dist` is served as public assets. The Worker handles byte ranges for the film when the asset backend returns a full response. The build supplies the size for backends that omit Content-Length.

## Cloudflare Workers Builds

For production pushes, connect the existing `xvp-foundation` Worker to `xvpfoundation/xvp` in the Cloudflare dashboard. Use branch `main`, root directory `apps/site`, build command `bash build-cloudflare.sh` and deploy command `npx cf deploy --prebuilt`. Leave automatic dependency installation enabled for the site and preview builds off.

Workers Builds compiles the player from the same commit, as it does for [xvp.app](../xvp-app/README.md#deployment), so the homepage always runs what is on `main`. It downloads the decoders with [`fetch-codecs.sh`](../../script/fetch-codecs.sh) and takes the encoded videos from xvpfoundation.com. Every video must match its SHA-256 digest in `published-media.json`. If a file is missing or different, the build stops and the website stays as it is.

The production watch paths must cover `*`, because any merge can bring a new contributor.

A new decoder or movie needs one full local build and the CLI deployment below. Then update the digests in `codecs/published.txt`, or those of the four MP4s and `seek.jpg` in `published-media.json`. The player and article share the first frame from the 1080p encode. After changing the movie, refresh the checked-in posters with FFmpeg and libaom, then build again.

```sh
ffmpeg -i dist/night-signal-1080.mp4 -frames:v 1 -vf scale=1280:720:flags=lanczos -q:v 2 -y src/night-signal-start.jpg
for width in 828 1280 1920; do
  ffmpeg -i dist/night-signal-1080.mp4 -map 0:v:0 -map_chapters -1 -frames:v 1 \
    -vf "scale=$width:-2:flags=lanczos,setsar=1" -c:v libaom-av1 -cpu-used 5 -still-picture 1 \
    -crf 26 -pix_fmt yuv420p -y "src/night-signal-start-$width.avif"
done
```

## Deploy with the Cloudflare CLI

The production Worker is `xvp-foundation`. It serves [xvpfoundation.com](https://xvpfoundation.com/) with workers.dev and preview URLs disabled. Set `CLOUDFLARE_ACCOUNT_ID` in the ignored `apps/site/.env` file or deployment environment. From `apps/site`, check the selected account and preview the bundle before publishing.

```sh
npx cf auth whoami
# If needed, sign in with npx cf auth login
npm run deploy -- --dry-run
npm run deploy
```

`cloudflare.config.ts` holds the address and the asset rules. `npm run build` makes the pages and runs `cf build`, which puts them and the Worker under `.cloudflare/output/v1` as [Cloudflare Build Output](https://developers.cloudflare.com/cf/projects/#deploy-a-prebuilt-build). The deploy script builds both and runs `cf deploy --prebuilt`. The Worker bundle contains the entrypoint, film sizes and standalone error page. Only `dist` goes into static assets. `dist/_redirects` holds the short addresses and `dist/_headers` the cache times. After the first deployment, check both: `curl -I https://xvpfoundation.com/features` answers 301, and `curl -I https://xvpfoundation.com/site.css` has `immutable` in `Cache-Control`. A new font needs a new file name, because browsers keep it for a year.

Cloudflare handles `www.xvpfoundation.com` at the zone level. A proxied `www` DNS record and the `www_to_apex` Single Redirect rule send HTTP and HTTPS requests to `https://xvpfoundation.com` with a 301, keeping the path and query string. The Worker serves the apex domain only.

## How the site is made

`build.mjs` writes the whole site to `dist`. [DESIGN.md](DESIGN.md) has the rules for how it looks, moves and speaks, and the parts that every page is made of. Read it before changing a page.

| Folder     | What is in it                                                                                                                        |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `pages/`   | One module for each group of pages. It exports them by address: `{ 'platforms/ios': { title, description, styles, scripts, body } }` |
| `content/` | News posts in `news/` and articles in `articles/`, mostly in Markdown                                                                |
| `data/`    | What pages say in more than one place: releases and links, goals, people, format names and a recorded session                        |
| `lib/`     | The frame around every page, the Markdown reader, and helpers for notes, charts, code and pictures                                   |
| `styles/`  | `site.css` for every page and `pages/` for what one page needs                                                                       |
| `scripts/` | `site.js`, which every page loads                                                                                                    |
| `src/`     | Files that are served as they are, and the recorded results                                                                          |

The modules beside `build.mjs` read the recorded results and feature data, or build the sample video, the brand guide and the article.

| Route                                        | Module in `pages/` | What it is for                                        |
| -------------------------------------------- | ------------------ | ----------------------------------------------------- |
| `/`                                          | `home.mjs`         | XVP plays, then the reasons to believe it             |
| `/platforms/` and one page for each platform | `platforms.mjs`    | What it takes, what works and what was measured there |
| `/platforms/features/`                       | `features.mjs`     | Every feature on every platform, with filters         |
| `/platforms/roadmap/`                        | `roadmap.mjs`      | The goals in order, and every planned feature         |
| `/formats/`                                  | `formats.mjs`      | Containers and codecs, with what was tested           |
| `/benchmarks/`                               | `benchmarks.mjs`   | Every result, ahead or behind, and the test lab       |
| `/downloads/`                                | `downloads.mjs`    | Get XVP: the players and the SDKs                     |
| `/docs/` and the SDK guides                  | `docs.mjs`         | How to use each SDK                                   |
| `/news/`                                     | `news.mjs`         | Posts and the feed                                    |
| `/articles/`                                 | `articles.mjs`     | Longer reading                                        |
| `/about/`                                    | `foundation.mjs`   | The foundation, its contributors and sponsors         |
| `/guide/`                                    | `guide.mjs`        | The brand kit                                         |

A preview can go to another folder, so that it does not touch the site that is running, and can load only some of the page modules: `SITE_OUT=.cache/preview SITE_PAGES=news,home node build.mjs`.

The site treats every platform as equal. A page that shows evidence for only some platforms says which ones, and says plainly where nothing was measured.

### Releases

`data/releases.mjs` has the version, the install lines and the link to the releases on GitHub, where every app and SDK is.

### Contributors

`contributors.mjs` asks GitHub who has a commit on `main`, and the build puts the list on the Foundation page. A merge that deploys the site brings it up to date. When GitHub does not answer, the build takes the people from the live site. If that fails too, the build stops and the website stays as it is. GitHub answers 60 times an hour for each address without a token. `GITHUB_TOKEN` in the environment of the build raises that.

The home and Foundation pages share the sponsors in `data/people.mjs`.

### News and articles

Add a Markdown file to `content/news/` or `content/articles/`. It starts with `title`, `date`, `summary` and `author`. `draft: true` publishes the post and makes the build name it until somebody has approved it. `lib/markdown.mjs` says what it understands, which includes tables, code and small charts.

### Results

The benchmark page compares XVP with the best other player in each test and says ahead, level or behind. [The statistics of the lab](../../lab/compare/report.mjs) decide. Numbers, verdicts and headlines come from the CSV files in `src/`, so a new recording changes them by itself. `results.test.mjs` counts them again from the rows. Don't write a result by hand.

The separate table of XVP seeks during playback uses `src/motion.csv`. It includes the browser’s frame counts for the whole run.

Three parts depend on files that may not exist yet. Without its file, a part is left out:

| File in `src/`                   | Part                                                                      |
| -------------------------------- | ------------------------------------------------------------------------- |
| `network.csv` and `network.json` | Streaming under network trouble                                           |
| `formats-without-ffmpeg.csv`     | A second XVP line for each platform, for a build with FFmpeg switched off |
| `downloads.csv`                  | The code that each kind of file needs                                     |

[bench/README.md](bench/README.md) says how to record them. The build refuses network results of a trial, of an unfinished run or with fewer than 10 rounds. To see that part before there are results, build it with made-up ones. The page then says that they do not count:

```sh
node bench/made-up.mjs .cache/made-up.csv
NETWORK_RESULTS=.cache/made-up.csv SITE_OUT=.cache/preview node build.mjs
```

### Features and roadmap

The feature table, the planned features and the counts on other pages come from `features.json`. Each row is a feature name followed by one status for each entry in `platforms`.

- `Yes` means that an app can use the feature today and that it does what its name says. It does not matter whether XVP, the browser or the system does the work, or whether the app has to turn it on.
- `Limited` means that an ordinary use of it can fail: a format is missing, only one of two player classes has it, it needs an add-on or a server, or nobody has proven it yet. `pages/features.mjs` says what the limit is, and the build fails without it.
- `Planned` means that it is not there, and puts the feature on the roadmap for that platform.
- The same gap gets the same status on every platform.
- `{ "claim": "Yes" }` records a status that nobody has confirmed against the code. The page says so and leaves it out of the counts.

Check a status against the code, tests or package README before changing it, and update `checked` to the date of the review. Filters keep their state in the address, so `/platforms/features/?platform=android&status=planned` links to one view.

### Pictures for shared links

`social.mjs` draws the card that a shared link shows. After adding a route, add its card there and its image description to `seo.mjs`, then run `node social.mjs`. Name routes to render only their cards, for example `node social.mjs benchmarks platforms/web`.

## Interactive article

[How video works](http://127.0.0.1:8787/articles/how-video-works/) is the web edition of the original standalone XVP article. Its chapters and glossary are in `content/articles/how-video-works.html`, and `article.mjs` puts them together. The exercises and media live in `src/articles/how-video-works/`. It takes the sample video of the homepage apart. The chapter clips, original compressed frame packets and decoder comparison are specific to this article.

The lines of the motion vectors belong to `clips/land.mp4` and `clips/pull.mp4`, four seconds each of `samples/night-signal.mp4` from 42 and 8 seconds. A clip and its `.bin` go together: after encoding one again, export its vectors again too, with FFmpeg's `export_mvs`. `reader.js` describes the file.

The frame tour reads `frames/packets.bin` from the start of the video packet at 30 seconds through the end of the last video packet before 32 seconds, including the intervening audio. Use the same encode for the offsets, sizes, presentation times, decoder configuration and example bytes in `reader.js`. Check the frame types and decoding order against the explanation in the tour.

The simulations run the engine's own decisions, compiled from `content/articles/how-video-works.rs` and kept in `reader.js`. That file says how to renew them.

The comparison loads the same Web SDK as the homepage on demand. The site build collects the license notices and links to the matching codec sources and relinking files from that SDK.
