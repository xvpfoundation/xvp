---
title: How we try to break XVP
date: 2026-12-23T13:32:48+01:00
summary: Our test lab cuts connections, lies to the player and damages its files. It is now public, and anyone can run it.
author: XVP Foundation
draft: true
---

A video that plays on a good connection proves little. Trouble comes from the train that enters a tunnel, the server that answers with half a file, and the hotel network that sends its login page where a video should be. So we built a lab that makes trouble on purpose. It is now public, as part of the [open source code](https://github.com/xvpfoundation/xvp).

It has already found mistakes that no person would have looked for. It gave 1,800 damaged streams to our new MPEG-4 decoder. One marker directly after another stopped the decoder, and a packet of 120 KB could keep it busy for minutes. Both are fixed, and both have a test.

This command starts a small storm on your own computer. Three browser engines play videos while the servers refuse, stall and cut off, and the lab checks every picture on the screen:

```Terminal
npm run lab:storm -- --browser chrome,webkit,firefox --sessions 27 --seed 1
```

If it finds something, [send us the seed](https://github.com/xvpfoundation/xvp/issues). With it, we can play the same failure again.

[How we test a video player](/articles/how-we-test-a-video-player/) explains how the lab works. The [benchmarks](/benchmarks/#lab) show its last results.
