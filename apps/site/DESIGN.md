# Design of xvpfoundation.com

The site has one job: a visitor should believe that XVP is the best way to play video, because
they saw it play and saw the proof. Simple on the surface, exact underneath.

## Principles

1. **One idea per section.** A headline of two to six words, one or two sentences, then the thing
   that proves it: a player, a chart, a table, code, a picture. Nothing else.
2. **Show the result, tuck away the method.** The number is on the page. Its conditions sit behind
   an "i" (`note`). Longer detail sits behind "see more" (`more`). Nothing is only in a tooltip
   that a reader needs in order not to be misled.
3. **Say where XVP loses.** A result that is behind is shown like one that is ahead. This is why
   the good numbers are believed.
4. **Every screen is first class.** Web is one of the platforms, not the main one.
5. **One place to get it.** Every app and SDK is on the releases page on GitHub, and
   `data/releases.mjs` holds that link. The web SDK is on npm too, the Android SDK on Maven
   Central and the Mac player on Homebrew. Name no other store or package registry, because none
   has XVP.

## Look

- **Type does the work.** Mona Sans, one family. Headlines wide (`--stretch-display`), heavy and
  tight. Body at 420. Sentence case. No uppercase labels, no letterspaced eyebrows.
- **Paper and ink.** White or near black, following the visitor's system through `light-dark()`.
  Test both. Use `band` for a contrasting section and reserve `lights-down` for the player.
- **One accent.** Teal on paper, mint on ink. It means "XVP" in charts, and "link" in text.
  Other players are neutral grey. Orange (`--chart-fault`) only for a fault.
- **The product is the picture.** The site is about XVP, not about its sample video. Pictures come
  from `lib/visuals.mjs`: screens, a recorded session, streams, numbered frames, the logo's shape.
  They are flat, in the logo's colors, and show something true. An app shows itself, in pictures of
  its real windows. The sample video may play inside a player or such a window, and the article that
  takes a video apart may use its frames. Nowhere else: no scene, no character and no name from it,
  in pictures, alt text, headlines or copy. Say "video", not "film".
- **Space and hairlines, not boxes.** Rows with a 1px line divide things.

## Not on this site

Grids of rounded cards with an icon on top. Pills and badges. Gradient text, glows, glass, blobs.
Icons that decorate a heading. Centred everything. Emoji. Numbers that count up. Things that fade
in on scroll. A label above a heading that repeats it. Tabular-nums on large numbers (Mona Sans
has slab ones). Invented quotes, logos, users, sponsors, contributors or numbers.

## Words

Plain and short. Say what a person gets. No "seamless", "blazing", "powerful", "next generation",
"effortless", "unlock", "robust", "cutting-edge". No em dashes. No "not X, but Y". No rhetorical
questions as headings. A heading says what the page or the part is, or what was measured: "XVP for
iOS", "Time to the first picture". No slogans, no two-word sentences, no full stop at the end. British or American spelling: American. Numbers exact, with units.

## Parts

Two pages that show the same kind of thing show it with the same part. Look here before you
write CSS. If a part almost fits, use it as it is.

Helpers: `lib/ui.mjs` has `note`, `more`, `bars`, `raceKey`, `list`, `number`, `escape`. `lib/visuals.mjs` has the pictures.
`lib/code.mjs` has `code`. `data/releases.mjs` has the version, the link to the releases and the install lines.

Small parts, `styles/components.css`: `button` (`quiet`, `small`), `go`, `actions`, `segments`,
`bars`, `code`, `more`, `prose`, `lead`, `key`.

| To show                          | Use             | Markup                                                                                                                        |
| -------------------------------- | --------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| The top of a page                | `page-top`      | `.page-top > (p.trail > a) + h1 + p + .actions`                                                                               |
| One idea                         | `chapter`       | `section.chapter > .chapter-head[.split] > h2 + p`, then the proof                                                            |
| The part to keep in mind         | `band`          | `section.band > .wrap`, at most one per page, both themes. `backdrop()` before `.wrap` puts the logo's shape behind the words |
| The same picture on all screens  | `screens-scene` | `everyScreen()`. Home page only                                                                                               |
| One device                       | `one-screen`    | `screen('tv' / 'laptop' / 'pocket' / 'phone' / 'corner', label)`                                                              |
| What the engine did              | `session`       | `session().html`, from `data/session.json`                                                                                    |
| In, through, out                 | `streams`       | `streams([{ name, next }])`. Platforms hub only                                                                               |
| A window of the Mac app          | `app-window`    | `appWindow(name, sizes, alt)`, from `src/macos/`. `first` for the one at the top of a page                                    |
| Pictures in a row                | `frames`        | `frames(first, count, rate, from)`                                                                                            |
| A picture beside words           | `duo`           | `.duo > screen() + div > h2 + p.lead + .actions`                                                                              |
| Links with a detail              | `rows`          | `ul.rows > li > a > strong + span`                                                                                            |
| A name and its explanation       | `rows pairs`    | `ol.rows.pairs > li > h3 + p`                                                                                                 |
| Contributors                     | `people`        | `ul.people[data-contributors]` with `faces()` in it. The Worker updates it                                                    |
| Requirements, versions, machines | `facts`         | `dl.facts > div > dt + dd`                                                                                                    |
| Big numbers                      | `stats`         | `dl.stats > div > dt + dd`                                                                                                    |
| A result with its chart          | `result`        | `.results > figure.result > (figcaption > span + strong + span) + bars()`                                                     |
| One mark per tested thing        | `marks`         | `.marks[.ours] > span + (.dots > i[.on]) + b`                                                                                 |
| A table                          | `table`         | `.table-frame[tabindex=0][role=region][aria-label] > table.table`                                                             |
| A long page                      | `indexed`       | `.indexed > nav.index + details.index-small + article`, mark the link with `aria-current`                                     |
| Search and filters               | `filters`       | `form.filters > input.field[.large] + .segments`                                                                              |
| How far a feature is             | `state`         | `span.state.works`, `.limited` or `.planned`, always with its word                                                            |
| The text of a page               | `as-markdown`   | `asMarkdown` from `lib/ui.mjs`, last in the `page-top` of a page that has Markdown                                            |
| Tabs                             | `segments`      | `data-tabs`, see the SDK part of `pages/home.mjs`                                                                             |

### Say it once

Repetition looks poor. Before a page is done, read it top to bottom and remove what was already said.

- No button or link in the page that is also in the header above it: no "Get XVP" and no "Read the
  docs" at the top. The first action of a page is the thing only that page has.
- The same address has one link on a page, in the place where the reader wants it.
- A sentence next to a chart, table or list says what it shows or how it was made. It does not repeat
  its numbers.
- "Open source", "free", "written in Rust", "every platform" and the version: at most once on a page,
  outside the footer.
- A heading, its first sentence and the first row never say the same thing in other words.
- A chapter that repeats another page is a link to that page.

Fixed choices, so that pages agree:

- `h1` only through `page-top`. `h2` in a `chapter-head` ends with a period when it
  is a sentence or a claim, and has none when it is a name ("Requirements").
- The same thing has the same name everywhere: "Get XVP", "Web SDK", "Apple SDK", "Android SDK",
  "test lab", "Works", "Works with limits", "Planned". Platforms in this order: Web, macOS, iOS,
  tvOS, Android, Windows, Linux.
- One strong `button` in a view, and the header's "Get XVP" counts. A page never repeats it.
- Font sizes, colors, radii and gaps come from `src/tokens.css`. No raw values in a page's CSS,
  except the size of something drawn.
- Space between chapters is `--chapter`, between a head and its proof `--section-gap`.

## A page

A module in `pages/` exports `{ 'some/address': page }` by default. A page has `title`,
`description`, `styles` (the array is required, even if empty), `scripts` and `body`, a string or a
function of `{ out, notice, pages }`. It starts with `page-top`: an optional `trail` link to its
parent, the `h1` and one paragraph. Its own styles go in `styles/pages/<name>.css` inside
`@layer page`, and are served as `/pages/<name>.css`. Scripts live in `src/`.

A control in focus has one line around it. Where it has a border, the ring takes the border's place, and it never stands beside another one.

Every page works without scripts, by keyboard, at 320px, at 200% zoom, and with reduced motion. With text at double size on a phone, `styles/large-text.css` puts everything in one column, so a part needs no rule of its own for that.
Tables scroll inside their own frame or restack; the page never scrolls sideways.

## Addresses

Addresses that exist today keep working, with their anchors. A page may move only with a redirect
in `worker.js`.

## Motion

Motion explains something or it is not here. `styles/motion.css` and `styles/visuals.css` hold all of it.

| What moves                                                                               | What it says                    | How                                                                                               |
| ---------------------------------------------------------------------------------------- | ------------------------------- | ------------------------------------------------------------------------------------------------- |
| Near screens pass faster than far ones, and on all of them the camera pulls back at once | One engine drives them all      | Scroll                                                                                            |
| The recorded session draws itself                                                        | This is what happened, in order | Scroll                                                                                            |
| Streams: uneven in, even out                                                             | What the engine is for          | Scroll                                                                                            |
| The picture goes to the corner                                                           | Picture in Picture              | Scroll                                                                                            |
| Bars fill in the time they stand for                                                     | You feel the difference         | Once in view. Put `data-chart` on the group and `${raceKey}` right after it if the bars are times |
| Marks light up one after the other                                                       | We tried every file             | Once in view                                                                                      |
| The page goes dark while the player plays                                                | Watch                           | Play and pause                                                                                    |
| Header stays, its marker glides, a row's name becomes the title                          | You are still in one place      | Page change                                                                                       |

- Never fade or slide content in just because it scrolls into view. No counting numbers. No scroll
  that is held or slowed. Nothing loops.
- A page adds no motion of its own beyond hover and focus. If a page needs one, it becomes a part.
- Everything is complete without motion, without scripts and on paper.

## The player app and the test lab

`apps/web`, `lab` and the codec notice use this language too. Their shared stylesheet is
`packages/xvp-web/public/assets/xvp-ui.css`. It ships with the SDK, so it cannot import
`src/tokens.css` and repeats the values it needs. Change a color, a radius or the type in both.

- The page follows the visitor's light or dark setting. The picture and its controls are always dark.
- A part of the workspace starts with a line. Only menus and dialogs are boxes.
- The home page has the finished player of the SDK. Its styles are its own, in
  `packages/xvp-web/src/ui/player.css`. After a change there, run `home.browser.mjs` and
  `accessibility.browser.mjs` too.
