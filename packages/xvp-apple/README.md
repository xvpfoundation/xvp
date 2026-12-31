# XVP for Apple platforms

**One Swift package that plays video and audio on iPhone, iPad, Mac and Apple TV.**

XVP plays streams and files with an engine written in Rust, and shows them with the decoders and renderers of Apple. You get one observable player, a SwiftUI view, and controls that fit each platform. It needs iOS 18, macOS 15 or tvOS 18.

## Play a video

```swift
import SwiftUI
import XVP

struct Movie: View {
  let url: URL
  @State private var player = Player()

  var body: some View {
    PlayerView(player)
      .task { try? await player.open(url, autoplay: true) }
  }
}
```

This is a whole player. It has a timeline with previews, subtitles, sound tracks, qualities, speed and Picture in Picture. On a Mac it takes the usual keys, and on Apple TV it works with the remote.

`open` returns once the player can start. It throws a `PlaybackError` that says what went wrong, and `player.status` shows the same to your views.

## Install

In Xcode, choose **File > Add Package Dependencies** and enter `https://github.com/xvpfoundation/xvp`. In a package of your own:

```swift
dependencies: [
    .package(url: "https://github.com/xvpfoundation/xvp", from: "0.4.0")
],
targets: [
    .target(name: "App", dependencies: [.product(name: "XVP", package: "xvp")])
]
```

To keep a copy in your project instead, take `XVP-Apple.zip` from the [releases](https://github.com/xvpfoundation/xvp/releases), unpack it and add its folder as a local package.

One package serves iPhone, iPad, Mac and Apple TV, with their simulators. Xcode puts only the part for your device into an app.

## What it plays

`Player` picks one of three routes for each source, and tries the next one if a route cannot play it.

| Route     | What does the work                               | Good for                                                         |
| --------- | ------------------------------------------------ | ---------------------------------------------------------------- |
| `.engine` | XVP's engine in Rust, with the decoders of Apple | HLS, DASH, Smooth Streaming, MP4 and Matroska                    |
| `.reader` | XVP's reader, with decoders of its own           | Rare formats, and an equalizer                                   |
| `.system` | AVPlayer                                         | FairPlay, video over AirPlay, and Picture in Picture on Apple TV |

AVPlayer can also take over for the engine while a television has the picture over AirPlay, and give it back after that:

```swift
options.playsVideoOverAirPlay = true
```

This works on iPhone and iPad, with sources that AVPlayer plays. It goes on at the same place and with the same tracks, without an equalizer. `isPlayingExternally` tells you about it. It is off because we have tried it only with a made-up television so far. Try it with a real one before you turn it on.

You can choose a route yourself:

```swift
var options = PlaybackOptions()
options.route = .system
try await player.open(url, options: options)
```

`player.activeRoute` is the one that plays now. `player.routeFailure` says why the first choice did not work.

## Open something

A `URL` is enough for most sources. A `MediaSource` says more about one:

```swift
var source = MediaSource(url, backups: [otherURL], headers: ["Authorization": token])
source.prepareRequest = { request, purpose in
  var request = request
  if purpose == .media { request.url = try await sign(request.url) }
  return request
}

var options = PlaybackOptions()
options.start = 90
options.audioLanguage = "ar"
options.maximumBitrate = 5_000_000
try await player.open(source, options: options, autoplay: true)
```

Headers from `headers` and `prepareRequest` stay with their server. XVP leaves them out when a server redirects to another one.

Subtitles in files of their own belong to the source as well. Each is a track, and loads once a viewer wants to read it:

```swift
source.subtitles = [
  SubtitleFile(englishURL, language: "en"),
  SubtitleFile(arabicURL, language: "ar"),
]
```

Headers go only to the server of the source, and XVP does not follow a server from HTTPS to HTTP. Bytes from your own storage come in as a `ByteSource`, and protected media as an `AVURLAsset` with its key session. Only AVPlayer can play an asset, so it cannot be combined with changes to sound or picture.

A file from a file picker needs `startAccessingSecurityScopedResource()` for as long as it plays. Call `await player.shutdown()` before you give the permission back. The viewer can rename or move the file while it plays.

The system lets an app load only `https://` addresses unless its `Info.plist` says otherwise:

- One server without HTTPS needs an entry under `NSExceptionDomains`.
- A player for any address, like the three examples, needs `NSAllowsArbitraryLoads`. `NSAllowsArbitraryLoadsForMedia` is not enough, because it only counts for AVPlayer.
- Servers in the viewer's own network need `NSLocalNetworkUsageDescription`.

## Control it

```swift
player.play()
player.pause()
player.skip(by: -10)
try await player.seek(to: 125)
player.rate = 1.5
player.repeatedSection = 60...75
```

`seek(to:)` lands on exactly the picture of that time, and returns when it is there. A newer seek takes the place of an older one. After the end `play()` starts over, and a seek plays on from there, unless somebody paused since. `player.step(.forward)` and `player.step(.backward)` pause and show the next picture or the one before, at any frame rate.

All state can be observed. Your view is drawn again only for what it reads:

| Property               | What it says                                                       |
| ---------------------- | ------------------------------------------------------------------ |
| `status`               | Loading, playing, paused, buffering, reconnecting, ended or failed |
| `isPlaying`            | Whether it plays, or will as soon as it can                        |
| `clock.time`           | The position, several times a second                               |
| `duration`, `timeline` | How long the source is, and where a viewer can go                  |
| `isLive`               | Whether it goes on while it is watched                             |
| `bufferedRanges`       | What can be shown without the network                              |
| `info`                 | Title, chapters, cover and what the service says of the stream     |

Only views that show the position should read `clock.time`. `player.currentTime` is the exact position at the moment you ask.

## Tracks

```swift
player.selectedAudioTrack = player.audioTracks.first { $0.language == "fr" }
player.selectedSubtitleTrack = nil
player.selectedVideoTrack = nil

let track = try await player.addSubtitles(data, label: "My subtitles")
player.selectedSubtitleTrack = track
```

For picture subtitles, pass the file bytes to `addSubtitles` or provide a URL in a `SubtitleFile`. XVP accepts Blu-ray `.sup` files up to 32 MiB and image-only IMSC documents with embedded PNGs up to 2 MiB. The engine and reader draw these pictures, including in Picture in Picture. The system player cannot draw them.

For an external text file, `player.searchableCues` gives the selected track's entire timeline. For two languages, choose a primary track and assign another track from `player.availableSecondarySubtitles` to `player.secondarySubtitleTrack`. The engine supports embedded tracks, separate files, two subtitle playlists and two bitmap tracks. `PlayerView` draws the second language above the first. Custom views can read `player.secondaryCues`. Adjust `player.secondarySubtitleDelay` in seconds. A positive delay moves the second language later. Choosing that track as the primary one removes it from the second position. Set `player.secondarySubtitleTrack` to `nil` to keep just the primary language.

The first subtitles follow the caption settings of the device: some viewers always want them, others only for a language that they do not speak. Set `options.subtitleLanguages` to decide it yourself.

The engine lists closed captions in recordings as each service sends text. It also reads QuickTime CEA-608 tracks and DVB teletext subtitle pages. On HLS and DASH, each language can use a caption service carried by the video or a separate subtitle rendition. Each playlist loads and retries independently.

On a seek, the engine reuses caption history where possible. With a caption service selected in a recording, it reads missing picture packets to recover lines that stay visible until an erase. Jumping far ahead in a remote recording can require substantial extra reads. Live streams can recover only what remains in the buffer or the playlist.

The engine samples ASS motion, fades, karaoke and leading style transforms on the media clock. Seeking or changing the delay also moves the effects. Picture in Picture uses plain text for readability. Complex drawing commands, 3D transforms and clipping require the styled software renderer.

DVD, Blu-ray and DVB picture subtitles keep their own colors and placement. The player draws them on the film, so `subtitleStyle` does not change them. They appear in `snapshot()` and Picture in Picture.

Without a choice of video track, the quality follows the network, the size of the view and what the device can show. `currentVideoTrack` is the one that plays now.

An HLS stream can say that a machine made a track or that it is a translation. `isMachineGenerated` and `isTranslation` tell you, and `name` says so in the menus.

Tracks of a file also say their size, frame rate, video range, channels and data rate, as far as the file knows them.

## Change the sound

```swift
player.equalizer = .dialogue
player.audioDelay = -0.15
```

Both work while the source plays, and stay for the next one. `XVPEqualizer(gains:)` takes ten gains of your own. Where a gain is positive, everything gets quieter by as much, so that loud sound does not distort. Positive values of `audioDelay` play the sound later. Negative values play it earlier. The default limit is 0.2 seconds in either direction.

For a local file, set `options.processing.allowsExtendedAudioDelay = true` before opening it to adjust by up to five seconds in either direction. A larger adjustment uses the reader so that it can seek the sound independently of the picture. If the next source cannot use the correction, the delay resets to zero.

The delay works with almost every source, also with HLS. It does not with those that AVPlayer plays, and with some live broadcasts that `.reader` plays. `canDelayAudio` tells you. The engine can equalize mono or stereo AAC-LC in MP4 and HLS without changing routes. When the effect is off it passes compressed audio to the system. For other formats the reader can take over at the same position with the same tracks. Check `canChangeSound` after opening the source.

Files with six channels keep them on this route, and the system makes them fit the loudspeakers or headphones.

On a Mac, the sound can go to another device than that of the system:

```swift
let outputs = try await XVPMacAudioOutput.choices()
try await player.selectAudioOutput(outputs.last)
```

If the device goes away, the player pauses and follows the system again.

## Your own controls

`PlayerView` takes any view as its controls. It hides them while the film plays. After a failure, `PlayerControls` show the reason and a button to try again. Call `player.play()` to reopen the same source at the last position, or at the live edge. Do the same in yours when `status` is `.failed`.

```swift
PlayerView(player) {
  VStack {
    Spacer()
    Button(player.isPlaying ? "Pause" : "Play") { player.togglePlayback() }
    PlayerTimeline(player)
  }
}
.videoScaling(.fill)
.subtitleStyle(SubtitleStyle(font: .title3))
```

`PlayerTimeline` works with a finger, a pointer and a remote, and shows small pictures. With a remote they come while the player is paused: left, right or a swipe look for a place, Select plays from there, and Back goes back. For one of your own, set `player.previewTime` while a finger is on it, and `player.previewImage` follows. `PlayerView(player) {}` shows no controls at all.

These change how the picture looks, while it plays:

```swift
PlayerView(player) {}
  .videoTransform(XVPVideoTransform(clockwiseQuarterTurns: 1))
  .videoAspectRatio(16 / 9)
  .videoColors(VideoColors(brightness: 0.1, saturation: 1.2))
  .subtitleSize(28)
  .subtitleInset(80)
```

The picture is turned, mirrored and enlarged without the subtitles. For a pinch, `transform.zoomed(to:around:movedBy:picture:)` keeps the point below the fingers in its place and the black bars out of sight. `subtitleInset` keeps them above controls of your own. Picture in Picture and `snapshot()` show the colors of the source.

On Apple TV, `.matchesDisplayMode()` asks the television for the frame rate and the range of the film.

## The system

Give the player something to show on the lock screen and in Control Center. Remote controls and headphone buttons then work too.

```swift
player.nowPlaying = NowPlaying(title: "Night Signal", artist: "XVP")
```

The player that was set or started last has these controls. Set `skipInterval` to choose how far their skip buttons and those of `PlayerControls` go. The arrow keys go 5 seconds. The player pauses for a phone call and when headphones are gone, also on a Mac. Set `handlesInterruptions` to `false` to do that yourself. To play on in the background, add the background mode for audio to your app and set the category of the audio session to playback.

`player.pictureInPicture` starts and stops the small window. The system gives it its buttons. Set `onReturn` to bring your own window back when the viewer asks for it there, and `onFailure` to say why the small window did not open.

## Ad breaks

The player shows the breaks that an HLS stream announces as interstitials, and goes on with the stream after them. `PlayerControls` count the ads down, and offer a button to skip them when the service does. For controls of your own:

```swift
if let ad = player.interstitial {
  Text("Ad \(ad.index + 1) of \(ad.count)")
  if ad.offersSkip {
    Button("Skip ad") { player.skipInterstitial() }
  }
}
```

`play()` and `pause()` act on the ad while one plays. `currentTime` and `timeline` are still those of the stream. An ad that does not load is left out. Set `options.playsInterstitials` to `false` to do all of this yourself.

`player.dateRanges` has everything that an HLS stream marks on its timeline with `EXT-X-DATERANGE`, such as programs and splice points, with all attributes. `events` tells when playback gets to one.

## Tell your delivery network

With `clientData`, each request says how playback goes, in the format of CMCD (CTA-5004). A delivery network can then serve the viewer who is about to run out of media first.

```swift
options.clientData = ClientData(contentID: "launch-day")
```

## Several in a row

```swift
let queue = PlaybackQueue(urls.map { .init($0) })
queue.repetition = .all
try await queue.next()

PlayerView(queue.player)
```

The player prepares the next item during the last ten seconds of each one, and goes on without a gap, also between files of different kinds. The status stays `.playing` then, so follow `queue.currentItem` to know what plays. What needs AVPlayer or FFmpeg starts anew, and so do a live stream, which begins where the show is by then, and an item from a server that repeats alone, which would be loaded again each time.

Set `queue.advancesAutomatically` to `false` to stop at the end of each one.

## Without a network

`Downloads` stores films and streams on the disk. Make one when the app starts, and keep it:

```swift
@main struct MovieApp: App {
  @State private var downloads = Downloads()

  var body: some Scene {
    WindowGroup { Shelf(downloads: downloads) }
      .backgroundTask(.urlSession(downloads.sessionIdentifier)) {
        await downloads.handleBackgroundEvents()
      }
  }
}
```

```swift
var options = Downloads.Options(maximumHeight: 1080)
options.audioLanguages = ["en", "ar"]
options.subtitleLanguages = ["ar"]
let item = downloads.add(url, title: "Night Signal", options: options)

try await player.open(item.source)
```

`item.source` plays from the disk once the item is `.finished`, and then asks no server for anything. Before that it plays from the network. A source from that time finds the files too, if the item is complete when its turn comes, so a queue needs no change. An item can be observed: `state`, `progress`, `receivedBytes` and `totalBytes`. `pause()`, `resume()` and `remove()` do what they say, and `downloads.items` lists all of them, also after the next start.

- It takes files, and HLS, DASH and Smooth Streaming on demand, clear or with AES-128. A live stream fails with `DownloadError.live`, and one that needs a licence with `.protected`. The server has to give parts of a file, so that a download can go on after a stop.
- A stream is stored in one quality: the best one that the device plays, up to 720 lines unless you set `maximumHeight`. Without a choice of languages, it has the sound that the player would choose, and no subtitles but forced ones.
- One `Downloads` with the same name works at a time. A second one waits until the first is gone, so do not keep both.
- The system goes on with its requests while the app sleeps, and after the system ended it. Nothing is lost when the app ends at any moment, but for the files that were on their way. If the viewer closes the app in the app switcher, the system stops them, and the next start goes on.
- Downloads wait for a network that costs nothing. Set `allowsExpensiveNetworkAccess` to let them use mobile data.
- Addresses with a token that ends: give the new one to `add` with the same `id`. What is stored stays.
- `prepareRequest` signs the requests, as for a `MediaSource`. XVP writes nothing of that to the disk. The system keeps a request until it has ended, and sends the same headers when a server points to another one.
- The files are in Application Support and in no backup.

A downloaded stream plays only on the route `.engine`. A film can also take `.reader`.

## Files that belong together

`MediaLibrary` knows from their names what files are, which ones are neighbors, and which subtitles belong to a film. It opens nothing, so list the folder yourself. Films from discs often keep their subtitles in a folder such as `Subs`: `holdsSubtitles` knows its name, and `below:` takes what is in it.

```swift
let films = MediaLibrary.neighbors(of: film, in: folder)
source.subtitles = MediaLibrary.subtitles(for: film, in: folder).map { file in
  SubtitleFile(file, language: MediaLibrary.language(ofSubtitles: file, for: film) ?? "")
}
```

`PlaybackPosition` reads a time that somebody types, and says whether a position is worth keeping for another day. It is for films of three minutes or more, and for sound of ten minutes or more. These rules come from the engine and are the same on every platform.

## Look closer

- `await player.snapshot()` copies the picture on the screen in its full size.
- `await player.statistics()` counts what was loaded, waited for and dropped, how long the start took, how long it has played, and which decoder makes the pictures.
- `player.events` tells what happens, for code outside of a view: each change of the status, a track or an item, each seek, and where breaks and date ranges begin.
- `player.info.sessionData` has what an HLS service says about the whole stream with `EXT-X-SESSION-DATA`, such as its title in several languages. XVP never loads the files that it names.

What a manifest announces for a moment is an event as well: a date range of HLS, or an event of DASH, such as a SCTE-35 message. It comes ahead of its `start`, once, and again after a seek:

```swift
for await case .metadata(let event) in player.events {
  if event.scheme.hasPrefix("urn:scte:scte35") { prepareBreak(at: event.start, event.data) }
}
```

The message of a date range is in its `attributes`, such as `SCTE35-OUT`. `player.dateRanges` keeps them, and `.dateRangeStarted` comes when playback gets there.

## Limits

- Video over AirPlay and FairPlay need the route `.system`.
- On Mac, iPhone and iPad, the `.engine` and `.reader` routes can show text in Picture in Picture. Both use the subtitle colors and a system font sized for the small window.
- Picture in Picture on Apple TV needs the route `.system`.
- There are no downloads on Apple TV. The system deletes the files of an app there whenever it needs the room.
- Ad breaks, CMCD, session data and the events of a manifest need the route `.engine`. On `.system`, AVPlayer plays the breaks by itself.
- `headers` and `prepareRequest` do not reach AVPlayer. A source that has them never takes the route `.system` by itself.
- The engine leaves an MP4 with cuts, which editors on Apple devices can make without coding the film again, to the next route.

## Privacy

XVP collects nothing and tracks nobody. Its privacy manifest names the two kinds of system functions that need a reason: it reads the size and the date of the files that it plays, and how much room the disk has for a download.

## More

- [XVPPlayer](docs/xvp-player.md): the older player, for effects, reverse playback, a cache for single files and more
- [Building the package](docs/building.md): for each platform, for a release, and with your own codecs
- [Example players](../../apps/README.md) for iPhone, Mac and Apple TV
- [Architecture](../../ARCHITECTURE.md#apple-platforms)

## Test

```sh
npm run check -- apple
```

[Building the package](docs/building.md#test) explains the tests on simulators.
