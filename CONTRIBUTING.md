# Contributing to XVP

Thank you for helping. You can report a problem, answer in an issue, improve a guide or send code, by hand or with a coding agent.

One Rust engine does the work, each platform has an SDK around it, and the players in `apps/` are built on the SDKs. [ARCHITECTURE.md](ARCHITECTURE.md) explains the design, and [Building and testing](docs/development.md) lists the tools you need.

## In short

1. Pick an issue with the label `help wanted`, and write there that you take it.
2. Send one small pull request for it, with a test.
3. Read every line before you send it. You answer for it, whoever or whatever wrote it.

Few people review many changes, so their time is what this project is shortest of. All rules here follow from that.

## Report a problem

Open an issue with the app or SDK and its version, the device and system, the format, the steps, and what you saw or heard. For a seek or a track switch, add the playback time. Share only media that you may publish, and remove tokens, signed addresses and private host names from logs and screenshots.

Report only what you saw happen yourself. We close reports that come from reading the code alone and show no effect.

Report a vulnerability [in private](SECURITY.md).

## Before you contribute

Contributions are voluntary. Contributing alone gives you no equity or right to payment, including a share of donations, sponsorships, revenue or proceeds from a sale of XVP.

We require a signed copyright assignment from the rights holder before we merge new code from outside the team. Before you start, ask a maintainer in the issue how to arrange it. You can report problems, suggest ideas and test XVP without signing anything.

Contributions are under the [license](LICENSE) of the files they change. Send only what you may give away under it.

## Pick something

Issues with the label [`help wanted`](https://github.com/xvpfoundation/xvp/issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22) are ready to be done, and those with `good first issue` need little knowledge of the project. Each says when it is done.

- Write in the issue that you take it. It is yours if nobody else did so before. After seven days without a draft or a question from you, somebody else may take it.
- Without the label, an issue is not decided yet. Talk about it there, and wait with the code.
- For an idea of your own, open an issue first. That saves you the work if it does not fit.

You need no issue to correct a guide, or to fix a mistake in fewer than 100 lines with a test that fails without the fix.

## Find your area

Read the guide of an area before you change it.

| Area    | Folders                                                           | Guide                                               | Check                      |
| ------- | ----------------------------------------------------------------- | --------------------------------------------------- | -------------------------- |
| Core    | `crates/xvp-{core,native,sound,picture,cipher}`, `xtask`          | [Crates](crates/CONTRIBUTING.md)                    | `npm run check -- core`    |
| Web     | `packages/xvp-web`, `crates/xvp-web*`, `apps/{web,xvp-app}`       | [Web SDK](packages/xvp-web/CONTRIBUTING.md)         | `npm run check -- web`     |
| Apple   | `packages/xvp-apple`, `crates/xvp-apple`, `apps/{ios,macos,tvos}` | [Apple SDK](packages/xvp-apple/CONTRIBUTING.md)     | `npm run check -- apple`   |
| Android | `packages/xvp-android`, `crates/xvp-android*`, `apps/android`     | [Android SDK](packages/xvp-android/CONTRIBUTING.md) | `npm run check -- android` |
| Lab     | `lab`, `crates/xvp-lab`                                           | [Lab](lab/CONTRIBUTING.md)                          | `npm run check -- lab`     |
| Site    | `apps/site`, `brand`, `skills`                                    | [Site](apps/site/CONTRIBUTING.md)                   | `npm run check -- site`    |

The [players](apps/CONTRIBUTING.md) have a guide of their own.

## Borders

Code points one way: apps → SDKs → bridges → core. Only tests and the lab may read across areas. `cargo xtask borders` finds imports that break this, by the rules in [`check.rs`](xtask/src/check.rs).

- The core knows no platform, and no other crate of the workspace.
- An app uses only the public API of its SDK. If something is missing, add it to the SDK.
- An SDK never reads from an app or the lab.
- Test clips that more than one area needs are in `testdata/`.

## Keep it small

A pull request does one thing and adds at most 400 lines, tests included. Fewer than 200 is better. GitHub refuses more from a fork. Lock files, test clips, the API reference and the recorded APIs do not count, and `node script/size.mjs` tells you the number.

Cut a larger change along the borders, and send the next part when the one before is merged:

1. The engine, with its tests.
2. The bridge together with the SDK that calls it.
3. The player.

Each part has to work without the next one. Say in the issue which parts will follow. Send refactoring that you need first as a part of its own. If a change cannot be cut, ask in the issue before you write it.

## Send a change

1. Add a test that fails without the change.
2. Update the guide when an API, a build command or a supported behavior changes. Document everything public in the code. The next release makes the [API reference](apps/site/README.md#api-reference) from that.
3. Run `npm run check`. It checks each area that differs from the main branch of your fork, so keep that one up to date.
4. Open a draft while you still work on it, and mark it as ready when the checks pass on your computer. GitHub tests only what is ready.
5. Say what you checked and on which platforms, and what you could not check. GitHub tests no playback on devices or in browsers. If you have no Mac, for example, that is fine as long as we know.

`packages/xvp-web/generated`, `packages/xvp-web/public/codecs` and `XVPBridge.xcframework` are built. Never edit them. Add no large media to git.

## Work with a coding agent

AI is welcome here. Point your agent at the issue and [AGENTS.md](AGENTS.md).

- Read the whole diff yourself. Remove anything unrelated and try the change if you can.
- Be ready to explain any line. A reviewer may ask what would break if you changed it and which test would catch it.
- Open the pull request yourself. Write the description and answer reviewers in your own words. Do not let an agent post on its own.

If you are an external contributor and AI generated any part of your change, say what it generated in the pull request description. Name the model if you know it. One sentence is enough.

Keep AI attribution and tool signatures out of commits, code, pull request titles and comments.

## What we close

We close these without a full review. It is no judgment about you, and you can try again.

- A feature or a refactoring without an issue marked `help wanted`.
- A change that is too large, or does several things.
- A change whose author cannot explain it, or that claims checks nobody ran.
- Tests that are deleted, skipped or weakened so that something passes.
- Code copied or translated from another project, such as a decoder from FFmpeg.
- Rewording, renaming or reformatting that nobody asked for.
- A new dependency that was not agreed on in the issue.
- A pull request without an answer for 14 days.

Whoever sends many such changes, or lets a program post here on its own, gets blocked.

## What happens next

You can have two pull requests open at a time. For your first one, a maintainer has to start the checks. They take up to six minutes, and test only what your change can affect: Rust, TypeScript, formatting and links. For the site, Android or Apple, a maintainer can start a longer check.

A maintainer then reads the change, and asks for corrections or merges it. Add commits and do not rewrite the branch, so that it stays clear what is new. All commits become one on `main`, with the title of the pull request. If you hear nothing for a week, write a comment.
