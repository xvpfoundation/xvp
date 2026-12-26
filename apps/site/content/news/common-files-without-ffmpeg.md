---
title: Common files, without FFmpeg
date: 2026-12-23T21:54:54+01:00
summary: FFmpeg can play almost anything, and on a web page it weighs megabytes. The files most people have now play without it.
author: XVP Foundation
draft: true
---

FFmpeg is the reason that old video still plays. Almost every player leans on it, and so does XVP. On a web page it has a price: the browser has to download it first. For XVP that is about 3.5 MB on top of the player, and most videos do not need any of it.

So we wrote the parts that most videos do need.

## Reading the file

A video file is a container. It lists where each picture and each piece of sound is, and when to show it. The browser can decode most of what is inside, but a page has no general way to ask it for the pictures in a file. Something has to read the list.

XVP now does this in Rust for MP4, QuickTime, Matroska, WebM and AVI. For HLS, it repackages the segments of most recorders. That meant learning what real recorders write: several slices in a picture, samples that are not square, gaps, and tracks that end early. The clock inside a transport stream even starts over every 26.5 hours. A viewer who watched through that moment used to lose the stream.

## Decoding what the browser cannot

Chrome and Firefox do not decode the video in Xvid and DivX files, and many browsers cannot decode Dolby Digital sound. We wrote decoders for both from the published standards: MPEG-4 Part 2 for pictures, AC-3 and E-AC-3 for sound. They share one small module, a download of about 0.08 MB.

They are smaller than FFmpeg and they are not faster. In 1080p our picture decoder manages 87 to 119 pictures per second on the Mac that measured it, between half and three quarters of what FFmpeg does. That is enough to play. We will keep working on it.

To check them, we let each decoder invent valid streams that use every corner of its format. FFmpeg decodes the same streams, and we compare. For sound, we compared 1,020 of them. Every one matched, up to rounding.

## What a page downloads now

These are the sizes for the 24 files of our [format comparison](/formats/), compressed the way a server sends them:

| What is loaded                    | Download | Files |
| --------------------------------- | -------: | ----: |
| XVP alone                         |  0.49 MB |     8 |
| With our sound decoder            |  0.57 MB |     2 |
| With our picture decoder          |  0.57 MB |     2 |
| With FFmpeg's reader              |  1.19 MB |     1 |
| With all of FFmpeg                |  3.98 MB |    10 |
| With FFmpeg and our sound decoder |  4.07 MB |     1 |

Nothing has to be chosen in advance. XVP looks at the file and fetches what it needs.

## Leaving it out

Some companies cannot ship FFmpeg, because of its size or its license. For them there is one setting:

```TypeScript
import { setFFmpeg } from 'xvp-web'

setFFmpeg(false)
```

After this, XVP never asks for a file of FFmpeg, and eight files can stay off the server: 24 MB, and all code under the LGPL. This is how the 24 files play then:

```dots
Play in full | 12 | 24
Play without sound | 3 | 24
Do not play | 9 | 24
```

FLV, WMV, MXF, ProRes, DTS and TrueHD still need FFmpeg. When it is off, `open` says so in an error that a program can read, and a video whose sound alone is the problem plays without it.

FFmpeg stays in the full package. For the rare file it is still the best answer there is, and we are grateful for it. The [Web SDK guide](/docs/web/) lists what needs it and what does not.
