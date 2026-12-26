---
title: How we test a video player
date: 2026-12-23
summary: A test has to know the right answer before it can call something wrong. For a video player we get it from four places.
author: XVP Foundation
draft: true
---

A calculator is easy to test, because two plus two has one answer. Playback has fewer of those. A video may start late because the network was slow, or because the player was. A picture may be right and come at the wrong moment. A pause may be a mistake, or the best that anyone could have done.

So a test needs more than trouble to put a player through. It needs to know what right would have looked like. We get that from rules, from a number in every picture, from a second opinion and from mistakes that we make on purpose.

## Rules that always hold

XVP makes its decisions about streaming in one place, an engine that opens no connection and reads no clock. Something else tells it what happened: a segment arrived, a request failed, the viewer pressed pause. It answers with commands: fetch this, add that to the buffer, start the clock.

A test can be that something else. It makes up the network, the screen, the viewer and the time, and an hour of video passes in milliseconds. It also checks each command against rules that hold for every video:

- Nothing in the buffer overlaps.
- Nothing is skipped in silence.
- Sound and picture of one moment stay together.
- Every session ends.

The rules leave open what the engine should do, and say what it may never do. That is why they work for sessions that nobody has thought of, and those are the ones we play. A random generator picks the video, the failures and each move of the viewer. In one run on December 23, 2026, the engine played 180,000 such sessions.

Everything random follows from one number, the seed. If session 2,914 fails on one computer, session 2,914 fails on every other.

The code that reads playlists, video files and subtitles gets the same treatment. The test damages a file at random and hands it over. A reader may refuse it. It may not crash, hang or return a time that makes no sense.

## A number in every picture

A perfect engine can still end in a wrong picture. Between the engine and your eyes there is a browser, with decoders and a clock of its own. So another test looks at the screen of a real browser.

The videos for this test carry a number in every picture, as a row of black and white blocks along the lower edge. The test reads the blocks from the screen and compares the number with the time that the player reports. At 25 pictures a second, picture 500 belongs at 20 seconds. A picture that is more than a tenth of a second away from its place is wrong.

```frames
500 5 25 20
The numbers as digits. The test reads them as blocks.
```

Then the weather turns bad. We call this test the storm. Servers refuse, stall, cut off and damage what they send. One answers with the login page of a hotel. The network changes its speed without warning. All the while a random viewer seeks, pauses, and changes speed and quality.

Waiting is the hard part to judge. A player with nothing left to show has to wait, so waiting alone is no fault. A session fails if the player waits for more than four seconds with six seconds in hand. It also fails if the player says that it plays while the picture stands still.

```storm

```

No session failed, and none of the 27,579 pictures that the test read was wrong. More than half of the sessions waited for less than a second in all.

The orange bars had one more problem. When no server has the next two seconds of a video, playback has to go on behind the hole. All 31 of these videos reached their end. The middle one waited for 0.75 seconds in all, and the middle one of the others for 0.85.

Two things belong next to these results. A run earlier the same day still had one failure in 36 sessions. And two browsers get some room: around a jump, WebKit and Firefox can report the time of a later picture for a moment, so the test allows two pictures in a row in WebKit and six in Firefox before it calls them wrong.

## A second opinion

A decoder does have a right answer. The standard says what sound a stream contains, so two decoders that follow it must agree, apart from rounding. For the second opinion we ask FFmpeg.

The difficulty is what to ask about. Real files use a small part of a format. A mistake in the rest could stay hidden for years, until somebody opens the one file that needs it.

So we turn our decoder around. Wherever it would read a choice from the stream, it makes one at random and writes it down. The result is a valid stream that uses almost everything the format has. It leaves out only what FFmpeg reads differently than the standard says.

Our decoder for AC-3 and E-AC-3 and FFmpeg have both played 1,020 of these streams. The difference between them is at least 101 decibels below the signal, which is rounding. Where the two disagreed on the way there, Apple's decoder and the text of the standard decided. That found mistakes in both.

The picture decoder for MPEG-4 is tested in the same way, and here the second opinion had a surprise. On a Mac, 6,000 made-up videos came out the same. On Linux, 374 of them differed. The cause was code in FFmpeg that is written for one kind of processor, so the test now asks for its plain code.

## Mistakes on purpose

One question is left. A test that always passes may have nothing to find, or it may have stopped looking.

To tell these apart, we keep a list of mistakes that somebody could make. These are three of them:

- One missing playlist keeps a video from starting.
- Sound from before the picture is kept.
- The first missing segment ends a live show.

A program makes one mistake at a time in a copy of the code and runs the tests. At least one of them has to fail. In the last large run, the tests noticed 189 of 191. The other two no longer changed anything the engine does, and left the list. It has grown to 202 since, and we have not yet run all of them together.

The list also has a place in our daily work. When we fix a mistake, we first write a test that fails without the fix. If the random tests should have found it, we teach them to do what they were missing. Then the mistake joins the list, so that nobody can remove its test without noticing.

## What this leaves open

No test proves that a player has no mistakes. Here is what these do not show.

- The storm runs in WebKit, the engine of Safari, but not in Safari itself. Safari 27.3 has its own test, a catalog of 240 videos, and played them all.
- The engine made the same decisions in 1,500 random sessions on macOS, Linux and Windows and in WebAssembly. Its builds for iPhone and Android have not been compared in this way.
- The random viewer presses buttons without a reason. People have reasons, and find other problems.
- Nothing here says how fast a player is. The [benchmarks](/benchmarks/) do.

The first of these tests needs nothing but Rust and a copy of the [source code](https://github.com/xvpfoundation/xvp):

```Terminal
cargo test -p xvp-core
```
