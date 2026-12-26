---
title: One engine for every web stream
date: 2026-12-23T08:52:31+01:00
summary: What to fetch, when to wait, when to play. One piece of Rust now decides, for HLS, DASH and Smooth Streaming.
author: XVP Foundation
draft: true
---

A stream is a video in thousands of small pieces. Somebody has to decide which piece to fetch next, in which quality, from which server, what to do when it does not arrive, and when the clock may run. Those decisions are what separates a video that keeps playing from a spinning circle.

Since today, one engine makes them for every stream that XVP plays on the web. It lives in the core that all our SDKs share. The TypeScript code that did this before is gone: the change added 1,789 lines and removed 7,202.

## It decides and does nothing else

The engine opens no connection, starts no thread and reads no clock. It has one way in and one way out. The page tells it what happened, such as "these bytes arrived" or "the viewer jumped to minute 40". The engine answers with commands, and the page carries them out.

```Rust
engine.handle(Event::Open { address, date }, now);

while let Some(command) = engine.poll() {
    carry_out(command);
}
```

This sounds like a limit. It is the reason that the engine can be trusted. The same events at the same times always give the same commands, so a session that went wrong can be recorded and played again. A test can invent a network that fails and a server that lies, and run an hour of video in milliseconds. [We do that a lot](/news/how-we-try-to-break-xvp/).

## Time in whole numbers

Computers usually keep time as a number with a decimal point, and that number is slightly off. In a video the small errors add up. One DASH video was 16.1 seconds long and came in pieces of 2.3 seconds, which makes seven pieces. The old code counted eight. The player asked for a file that does not exist, right at the end.

The engine counts in whole numbers, and all tracks of a stream share them. The piece that never existed is no longer requested.

## What we fixed on the way

Moving old rules to a new place means reading each of them again. These mistakes came to light, and are gone:

- A jump to the oldest moment of a live show went back to live.
- A change of server could skip a piece of the sound.
- Subtitles of long live shows could drift away from the picture.
- A DASH quality that disappeared for a while and came back ended playback.

The new engine also knows more about live shows. It joins at the distance that the service asks for, it finds its way back when a viewer falls behind, and it loads unfinished pieces early if the server offers them.

## The same engine in the apps

The engine now also runs streams on iPhone, iPad, the Mac, Apple TV and Android. There it hands the pictures to the decoders of the device.

A stream that recovers in a browser recovers the same way on a television, because the same code decides. The [roadmap](/platforms/roadmap/) shows what comes next.
