# How the streaming players are compared

This method was fixed before the first result that counts. Single trial runs came before that, to find faults of the test, so we had seen how the players behave.

## Questions

1. How long does a viewer wait for the first picture?
2. How long does playback stop while the network is slow or changes?
3. Does the film reach its end when servers and media fail, and how much of it does the viewer see?
4. What picture quality does the viewer get meanwhile?
5. How much code does the browser load?

There is no overall score. Its weights would be our opinion.

## Players

Every player is the newest version that we had when the comparison began, as its authors publish it. Versions and SHA-256 digests are in the results.

- HLS: XVP, hls.js, Shaka Player and Video.js
- DASH: XVP, dash.js, Shaka Player and Video.js

Each one runs with its default settings, in the same place of 1280 by 720 pixels, muted, and starts on its own. It is set up as its documentation shows:

| Player       | Setup                                                                                                                            |
| ------------ | -------------------------------------------------------------------------------------------------------------------------------- |
| XVP          | `createPlayer(place)`, `muted`, `open(url)` without a hint about the format, `play()`                                            |
| hls.js       | `new Hls()`, `attachMedia(video)`, `loadSource(url)`                                                                             |
| dash.js      | `MediaPlayer().create()`, `initialize(video, url, true)`                                                                         |
| Shaka Player | its polyfills, `new shaka.Player()`, `await attach(video)`, `load(url)`                                                          |
| Video.js     | an element of the class `video-js`, `videojs(video, { autoplay, muted, width, height })`, and after `ready` `src({ src, type })` |

`video` has `autoplay` and `muted`. An application can help some players to recover from an error, and the test does that:

- hls.js: `recoverMediaError()` after a fatal media error, at most once in five seconds, as in its documentation. `startLoad()` one second after a fatal network error. Its documentation leaves that error to the application and advises against an immediate `startLoad()`, so the second is our choice.
- Shaka Player: `retryStreaming()` one second after a critical network error. The method is from its documentation, and the second is our choice.
- dash.js, Video.js and XVP get no help. We found no such advice for them.

## The film

40 seconds at 25 pictures a second, in three qualities: 240p at 250 kbit/s, 480p at 900 kbit/s and 720p at 2.5 Mbit/s. The sound is a track of its own. Segments are two seconds long. Every player gets the same files.

Every picture carries its number as a row of black and white columns. The test reads that number from each picture that the browser shows. So it does not depend on what a player says about itself.

## Conditions

The server limits all answers of a session together to one bit rate and delays each by a fixed time. The code of the players comes over the same link, compressed with gzip. The browser is told that delay and the first rate, or 1.55 Mbit/s for `changing`, because it cannot measure a connection to its own computer. Video.js and Shaka Player use what it says.

| Name     | What happens                                                                        |
| -------- | ----------------------------------------------------------------------------------- |
| steady   | 8 Mbit/s and 40 ms                                                                  |
| slow     | 1.2 Mbit/s and 100 ms                                                               |
| changing | A new rate between 0.3 and 8 Mbit/s every 2 to 5 seconds                            |
| collapse | 8 Mbit/s, and from second 10 to 25 only 0.3 Mbit/s                                  |
| errors   | Steady, but one in ten media requests gets the answer 503                           |
| cut      | Steady, but one in ten media answers breaks off in the middle                       |
| silent   | Steady, but one in twenty media requests never gets an answer                       |
| outage   | Steady, but from second 10 to 18 every request gets the answer 503                  |
| missing  | Steady, but one segment of picture and sound is missing (404) in every quality      |
| broken   | Steady, but one segment of picture and sound is noise in every quality              |
| backup   | Steady. The manifest names two hosts, and the first one fails for good in second 10 |

The seconds count from the request for the manifest. Whatever is random follows from the seed of the run and the number of the round. In one round, every player meets the same trouble: the same segments fail, in whatever quality it asks for them. A request for a segment that is repeated can fail again.

These faults are ones that XVP is built for, and its own tests produce similar ones. That is a bias in the choice of questions. The way they are measured is the same for everyone.

## A session

One session is one player in one condition, in a new headless Chrome process with an empty cache. The page adds the code of the player, creates it and opens the manifest. The session ends when the video element reports its end, or 100 seconds after it began.

Every round runs all players in all conditions once, in a random order that follows from the seed and the number of the round. Three sessions run at once, and together they need less than a tenth of the eight processors.

The computer has to be idle. The program does not start, and waits before each round, while other work takes 15% of the processors or more. If the processors were more than 35% busy during a session, or the browser or the computer failed, that session is repeated up to twice, with the same trouble. The results say how busy the computer was, and list each repeated session with its reason. An error of the player is a result and is never repeated.

## What is measured

- **First picture:** from adding the code of the player to the first picture that carries a number. It includes the download and the compilation of the code.
- **First picture, code ready:** the same from opening the manifest.
- **Waiting:** the time without a new picture after the first one, counted where it lasts for more than 0.25 seconds. A picture that comes again is not new. A session that does not finish waits until second 100.
- **Seen:** how many of the 1,000 pictures were shown, or lie between two shown ones that are at most 0.25 seconds apart.
- **Finished:** the video element reported its end, and a picture from the last 0.25 seconds of the film was shown.
- **Wrong:** how many pictures did not carry the number that belongs to their time. This checks the test.
- **Quality:** the average height of the pictures shown.
- **Code:** the bytes of all scripts and WebAssembly that the session requested, with and without gzip.

## Statistics

- Each value is a median over the rounds. Its interval holds the true median with a chance of at least 95%. It is the exact one of the sign test, which assumes nothing about the distribution and also holds for few rounds.
- Players are compared in pairs within a round, because they met the same trouble there. We take the median of these differences, with an interval of the same kind.
- We call a player better only if three things hold. That interval excludes zero. The difference stays clear among all the comparisons that we show, with the procedure of Benjamini and Hochberg: of all differences that we call clear, at most 5% are expected to be chance. That is exact for independent comparisons. Ours share the sessions of XVP, so it is approximate. And a viewer could notice it: at least 100 ms for the first picture, 250 ms of waiting, 1% of the film or 10% of the height. Everything else is a tie.
- A tie does not prove that two players are equal.
- There are 12 rounds. The number is fixed before the first one, and the program refuses to change it later. Stopping when the results look good would make them worthless. With 12 rounds, a difference that shows in every round is clear as soon as four of the 396 are like that.
- In a session without any picture, the first one counts as infinitely late, the height as zero, and the waiting as 100 seconds.
- No session is left out because of its result.

All sessions are published as one row each, with the program that measured them.

## Limits

One browser, one computer and one film. No sound was checked. The servers use HTTP/1.1. Results on a phone, a television or a real network will differ.

The intervals describe how results vary on this computer. They say nothing about other computers or films.
