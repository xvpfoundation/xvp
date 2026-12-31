# XVP for Android

**One Kotlin player for video and audio, for phones, tablets and televisions.**

XVP plays streams and files with an engine written in Rust, and shows them with the decoders of the device. You get one player whose state is a single value, a composable with finished controls, and views for apps without Compose. It needs Android 8.0 and a 64-bit processor.

## Play a video

XVP is on Maven Central, where new projects look already. Add one artifact:

```kts
// app/build.gradle.kts, inside dependencies
implementation("com.xvpfoundation.xvp:xvp-android-ui:0.4.0")
```

To keep the files yourself, unpack `XVP-Android.zip` from the [releases](https://github.com/xvpfoundation/xvp/releases) in the folder of your project, or [make it](docs/building.md#make-the-artifacts), and name its repository:

```kts
// settings.gradle.kts, inside dependencyResolutionManagement.repositories
maven { url = uri("XVP-Android/repo") }
```

This is a whole player:

```kotlin
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            VideoPlayer(retainXvpPlayer(Media("https://example.com/film.m3u8"), playing = true))
        }
    }
}
```

It has a timeline with small pictures, chapters, subtitles, languages, qualities and speed, and works with a finger, a mouse, a keyboard, a remote control and TalkBack. It goes on through a rotation, comes back to the same place after the system has ended the app, pauses when the viewer leaves, and says what went wrong. Its words are in English and Arabic.

## With views

`XvpPlayerView` is the same player with the same controls. It works in every `ComponentActivity`, and so in every `AppCompatActivity`. Put it into a layout, and keep the player in a view model:

```xml
<com.xvpfoundation.xvp.ui.XvpPlayerView
    android:id="@+id/video"
    android:layout_width="match_parent"
    android:layout_height="wrap_content" />
```

```kotlin
class FilmModel(val player: XvpPlayer) : ViewModel(player) { // the view model closes the player
    init {
        player.play(Media("https://example.com/film.m3u8", title = "Night Signal"))
    }
}

class FilmActivity : ComponentActivity() {
    private val model: FilmModel by viewModels {
        viewModelFactory { initializer { FilmModel(XvpPlayer(applicationContext)) } }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.film)
        findViewById<XvpPlayerView>(R.id.video).player = model.player
    }
}
```

`app:xvp_accent` gives it your color, and `input` and `settings` are properties.

`XvpVideoView` shows the video and its subtitles without controls. It is in `xvp-android`, which brings no Compose.

Whoever makes a player closes it. `retainXvpPlayer` and `ViewModel(player)` do it by themselves.

## Open something

```kotlin
player.play(
    Media(
        "https://example.com/film.mpd",
        id = "film-42", // the same ID is the same film, whatever its address is
        title = "Night Signal",
        artwork = "https://example.com/film.jpg",
        start = 90.seconds,
        backups = listOf("https://other.example.com/film.mpd"),
    )
)
```

`open` does the same and waits with the first picture. An address can be `https`, `content`, `file`, `android.resource` or `data`, or a path. From a picker take `uri.toString()`. Android refuses `http` without encryption until the network security configuration of your app allows it.

A second call with the same ID goes on where the film is, so nothing starts over by accident.

## Control it

Every command works from any thread, returns at once, and never throws because of media, a server or a device. The last one counts.

```kotlin
player.togglePlay()
player.seekTo(2.minutes) // exactly there
player.seekBy(-10.seconds)
player.stepForward()
player.setSpeed(1.5f)
player.setRepeatedRange(60.seconds..75.seconds)
```

After the end `play()` starts over, and a seek plays on from there, unless somebody paused since.

`player.state` is a `StateFlow` with everything that changes in steps, all of one moment:

```kotlin
val state by player.state.collectAsStateWithLifecycle()
BasicText(if (state.isWaiting) "One moment …" else state.metadata.title.orEmpty())
```

| Property                         | What it says                                                                                   |
| -------------------------------- | ---------------------------------------------------------------------------------------------- |
| `status`                         | Idle, loading, playing, buffering, reconnecting, interrupted, paused, ended or failed, and why |
| `canPause`, `isWaiting`          | Whether a button should offer to pause, and whether to show that it takes a moment             |
| `media`, `queue`                 | What is open, and what comes next                                                              |
| `duration`, `isLive`             | How long it is, and whether it goes on while it is watched                                     |
| `videoSize`                      | The shape of the picture, or null for sound alone                                              |
| `tracks`, `chapters`, `metadata` | What there is to choose from, and what the media says about itself                             |
| `error`                          | Why it cannot be played                                                                        |

An HLS service can say more about a film, such as its title in several languages (`EXT-X-SESSION-DATA`). That is in `metadata.sessionData`. The player never loads the files that it names.

The position moves all the time, so it is a function and no state. Ask `player.position()` for every picture if you like. `player.progress(every = 1.seconds)` is a `Flow` for texts.

## Several in a row

```kotlin
player.play(episodes, index = 3)
player.next()
player.setRepeat(Repeat.All)
player.updateQueue { queue -> queue.items.filterNot { it.id == "episode-7" } }
```

The next item loads while the last seconds of the one before play, and follows without a gap if it has the same format. Another format, an ad, a clip, a live stream or a slow network can bring a short pause. `retainXvpPlayer` takes a list as well. With markers, the controls offer to skip the intro and the credits:

```kotlin
val episode = Media(
    "https://example.com/episode-4.m3u8",
    title = "Episode 4",
    artist = "Night Signal",
    markers = listOf(Marker(MarkerKind.Intro, 40.seconds, 95.seconds), Marker(MarkerKind.Credits, 51.minutes)),
)
```

## Go on where the viewer stopped

```kotlin
val player = XvpPlayer(context, resumeStore = ResumeStore.onDisk(context))
```

Each item then begins where the viewer left it, by its ID, unless it has a `start`. Whoever leaves during the closing credits has seen all of it, and a song or a short clip begins at its beginning. To know the place on every device of a viewer, keep it on your server:

```kotlin
class AccountPlaces(private val account: Account) : ResumeStore {
    override suspend fun load(mediaId: String): Duration? = account.place(mediaId)

    // Null says that the viewer has seen it to its end.
    override suspend fun save(mediaId: String, position: Duration?, duration: Duration?) =
        account.setPlace(mediaId, position)
}
```

## Languages and subtitles

By itself, the player takes the languages of the device, and shows subtitles as the viewer has set them in the accessibility settings of Android. `state.tracks` has what there is to choose from:

```kotlin
val tracks = player.state.value.tracks

tracks.audio.find { it.language == "fr" }?.let(player::selectAudio)
player.selectSubtitles(null) // off
player.selectVideo(null) // the player chooses the quality again
```

A track also says whether a machine made it (`isMachineGenerated`) and whether it is a translation (`isTranslation`), if an HLS stream tells. `displayName` and the menus of the controls show both.

To show two languages, choose the first with `player.selectSubtitles(track)`. Pick another track from `player.availableSecondSubtitles()` and pass it to `player.selectSecondSubtitles(track)`. The second language lasts for this item. Pass `null` to turn it off and keep the first language.

Either language can come from the film, an HLS or DASH subtitle playlist, or a separate file. You can show two subtitle playlists or two picture tracks together. When two picture subtitles overlap, the second moves above the first if there is room. For full-screen pictures, each gets half the screen.

CEA-608 and CEA-708 services appear in `state.tracks` as the player finds them in the video or reads them from a playlist. You can select one alongside another service, a subtitle playlist or a DVB teletext subtitle page. In a film, seeking restores captions that began before the nearest keyframe. For a QuickTime `c608` track in an MP4 file, the player reads CC1.

With TalkBack on, choose “Read subtitles aloud” in the subtitles menu to hear new lines of the first language, including forced subtitles. It starts off. To opt in from an app, pass `isSpoken = true` to `VideoSubtitles` in the `subtitles` slot of `VideoPlayer`.

While subtitles are on, the subtitles menu lets the viewer move them up to three seconds earlier or later in half-second steps. The list also includes the current value set by the app with `player.setSubtitleDelay(delay)`. A positive value delays both languages.

Color and emphasis come from the subtitles. The viewer’s own caption style takes precedence over colors and fonts. With a trusted Matroska film, set `Media(uri, embeddedFonts = true)` to load up to four attached TrueType or OpenType fonts of at most 2 MiB each for ASS or SSA subtitles. This is off by default because Android parses the font files. An unreadable or missing font leaves the usual one.

With ASS or SSA subtitles, `XvpVideoView` and `VideoPlayer` follow the script’s timing for movement, fades, changes in size and color, rotation and karaoke. Pausing freezes both languages. Seeking and changing the subtitle delay take the effects to the new time. Media3 uses its own text renderer and can show only the effects that its cues support.

Subtitles can also come in files of their own. Open up to 2 MiB of text (such as SRT, WebVTT, ASS or TTML) or 32 MiB of Blu-ray subtitles (`.sup`):

```kotlin
val film = Media(
    "https://example.com/film.mp4",
    subtitles = listOf(SubtitleFile("https://example.com/film.de.srt", language = "de")),
)
player.addSubtitles(SubtitleFile(uri.toString(), label = "My file")) // later, such as one that the viewer has picked
```

The player chooses by its `PlaybackPreferences`, and a viewer who picks a language changes them. Save them, and the next film speaks the same language:

```kotlin
val saved = PlaybackPreferences.decode(settings.getString("playback", null))
val player = XvpPlayer(context, saved ?: PlaybackPreferences(audioLanguages = listOf("ar", "en")))

// When the viewer leaves. What they have chosen is in it.
settings.edit().putString("playback", player.state.value.preferences.encode()).apply()
```

They also limit the quality: `maxHeight`, `maxHeightOnMetered` and `maxBitrate`.

A film has 24 pictures a second, which stutter on a TV that refreshes 60 times. From Android 12 on, the player asks the TV to change for anything longer than ten minutes. Most TVs go dark for a moment then, so Android does it only if the viewer has allowed that in the settings. A stream has to say its rate for that, as `FRAME-RATE` in HLS or `frameRate` in DASH. `matchesFrameRate = false` never asks for it.

## Live

A live stream can be paused, and seen again as far back as its server keeps it.

```kotlin
player.seekBy(-30.seconds) // as far back as the server keeps the stream
player.seekToLive()
player.progress().positionAt(goal)?.let(player::seekTo) // the date of a goal, if the stream has dates
```

`progress().behindLive` says how far behind the viewer is, and `PlaybackPreferences.liveDistance` how close to stay. After a break without a network, playback goes on by itself.

The player shows the ad breaks that an HLS stream announces as interstitials. `state.ad` is the one that plays, and the controls offer to skip it if the service allows that. `Media.playsAds = false` leaves them out.

What a manifest announces for a moment is an event: a date range of HLS, or an event of DASH, such as a SCTE-35 message in either of them. It comes ahead of its `start`, so there is time to prepare something:

```kotlin
val player = XvpPlayer(
    context,
    onEvent = { event ->
        if (event is PlayerEvent.TimedMetadata && event.scheme.startsWith("urn:scte:scte35")) {
            prepareBreak(event.start, event.data)
        }
    },
)
```

## Sound in the background

The player pauses when the viewer leaves the app or unplugs the headphones. For a call it pauses too, and goes on afterwards. With a `PlaybackSession` of the artifact `xvp-android-session`, it plays on without the app:

```kotlin
/** One for the whole app, so an episode goes on when its screen is gone. */
class Podcasts(context: Context) {
    val player = XvpPlayer(
        context,
        audio = AudioOptions(AudioContent.Speech),
        resumeStore = ResumeStore.onDisk(context),
    )
    val session = PlaybackSession(
        context,
        player,
        buttons = listOf(SessionButton.seekBack(10.seconds), SessionButton.seekForward(30.seconds)),
    )
}
```

That is all. The artifact brings the service, the notification and the permissions, and the viewer has to permit nothing. The lock screen, headsets, watches and voice commands on a TV control the player as well. A video on a TV stops with the app, as Google wants it. If you publish on Google Play, declare in the Play Console that your app has a foreground service for media playback.

Without buttons of your own, a single item has ten seconds back and forward. `SessionButton.shuffle()` and `SessionButton.repeat()` are there too, and `SessionButton("like", "Like", R.drawable.heart) { … }` makes any other. Set `session.playsInBackground` to false, and the player pauses again when nobody sees the app. In Compose, `retain(player) { PlaybackSession(context, player) }` keeps a session beside the player of a screen, as the [example app](../../apps/android/src/main/kotlin/com/xvpfoundation/xvp/android/PlayerScreen.kt) does.

With a `PlaybackLibrary`, people choose an episode in their car, and Android offers the last one after a restart of the phone, also with "play" on a headset:

```kotlin
class PodcastLibrary(private val shows: Shows, override val session: PlaybackSession) : PlaybackLibrary {

    override suspend fun children(parentId: String?): List<LibraryItem> =
        if (parentId == null) {
            shows.all().map { LibraryItem(it.id, it.title, isFolder = true) }
        } else {
            shows.episodes(parentId).map { LibraryItem(it.id, it.title.orEmpty(), it.artist) }
        }

    override suspend fun queue(itemId: String): PlaybackQueue? {
        val episodes = shows.episodesBeside(itemId)
        val index = episodes.indexOfFirst { it.id == itemId }
        return if (index < 0) null else PlaybackQueue(episodes, index)
    }

    override suspend fun lastPlayed(): PlaybackQueue? = shows.lastEpisode()?.let { queue(it.id) }
}

class PodcastApp : Application(), PlaybackLibraryHost {
    val podcasts by lazy { Podcasts(this) }
    override val library by lazy { PodcastLibrary(Shows(), podcasts.session) }
}
```

Name the `Application` in your manifest, and switch the library on in `res/values`:

```xml
<bool name="xvp_library">true</bool>
```

Android itself, and the apps that it trusts with the media controls, can look into the library. `PlaybackLibrary.allows` decides about all others. For Android Auto, your app also needs its [entry in the manifest](https://developer.android.com/training/cars/media/auto).

If your app already uses Media3, stay with its `MediaSessionService`. `asMedia3Player` of `xvp-android-media3` connects the player, and takes the place of `PlaybackSession`:

```kotlin
class PlaybackService : MediaSessionService() {
    private lateinit var player: XvpPlayer
    private lateinit var session: MediaSession

    @OptIn(DelicateXvpApi::class)
    override fun onCreate() {
        super.onCreate()
        player = XvpPlayer(this).apply { setPlaysInBackground(true) }
        session = MediaSession.Builder(this, player.asMedia3Player()).build()
    }

    override fun onGetSession(controllerInfo: MediaSession.ControllerInfo): MediaSession = session

    override fun onDestroy() {
        session.release()
        session.player.release()
        player.close()
        super.onDestroy()
    }
}
```

The documentation of `asMedia3Player` says what your manifest needs for it. The [example of a podcast app](media3/src/androidTest/kotlin/com/xvpfoundation/xvp/media3/Podcasts.kt) also goes on after a restart of the phone.

## Pitch and equalizer

```kotlin
player.updateAudioEffects { it.copy(pitch = -2f) } // two semitones lower, at the same speed

// In dB for each band, from 31 Hz to 16 kHz.
player.updateAudioEffects { it.copy(equalizer = listOf(6f, 4f, 2f, 0f, 0f, 0f, 0f, 1f, 2f, 2f)) }
```

They count for every item until you change them. `AudioEffects.bands` has the middle of each band for your sliders.

## Full screen and Picture in Picture

Change the size of the same call, and the picture never goes away:

```kotlin
@Composable
fun FilmScreen(film: Media) {
    val player = retainXvpPlayer(film, playing = true)
    val pip = rememberPictureInPictureState(player)
    var isFullscreen by rememberSaveable { mutableStateOf(false) }
    val isAlone = isFullscreen || pip.isActive
    BackHandler(enabled = isFullscreen) { isFullscreen = false }

    Column {
        VideoPlayer(
            player,
            Modifier.then(if (isAlone) Modifier.fillMaxSize() else Modifier.fillMaxWidth()).pictureInPictureSource(pip),
            controls = { PlayerControls(player, it, onFullscreenClick = { isFullscreen = !isFullscreen }) },
        )
        if (!isAlone) FilmDetails(film)
    }
}
```

The small window opens when the viewer leaves while the video plays. In the manifest, the activity needs `android:supportsPictureInPicture="true"`, and `android:configChanges="orientation|screenLayout|screenSize|smallestScreenSize"` so that the video keeps its surface. The bars of the system belong to your window, so hide them there, as the [example app](../../apps/android/README.md) does.

## When something goes wrong

A lost connection is no error. The player tries again by itself, and while the device has no network, it waits for one. Only what is opened without a network fails at once. What the player cannot solve is in `state.error`. The finished controls show it with a button to try again. An app can do more:

```kotlin
val error = player.state.value.error
if (error is XvpException.Http && error.status == 403) {
    signIn()
} else if (error != null) {
    show(error.userMessage(context)) // a sentence in the language of the viewer
}
```

| `XvpException`       | What happened                                                                                                        |
| -------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `Network`            | The server does not answer, or there was no network to begin with                                                    |
| `Http`               | The server refused, with a `status`                                                                                  |
| `Blocked`            | Android or your app does not allow the address, such as `http`, the home network or a file                           |
| `Unsupported`        | Nothing here decodes it. `missing` names the MIME types, and `playsWithFfmpeg` says whether the add-on would play it |
| `Damaged`, `Storage` | The media is broken, or its file is gone                                                                             |
| `Output`             | Every decoder or sound device that could play it gave up                                                             |
| `Download`           | It plays, but it cannot be downloaded. `problem` says why, such as a live stream or a full disk                      |
| `NativeLibrary`      | The app has no engine for this processor. Look at your ABI filters                                                   |
| `Internal`           | A mistake of ours. Please send us `player.report()`, which names no address and no title                             |

`player.play()` tries again at the same place, and `error.canRetry` says whether that can help. A `code` such as `http.404` never changes, so count by it.

## Know how it went

```kotlin
val player = XvpPlayer(
    context,
    onEvent = { event ->
        if (event is PlayerEvent.Finished) {
            val seen = event.statistics
            analytics.send(event.media.id, seen.startDelay, seen.played, seen.stallCount, event.error?.code)
        }
    },
)
```

Every item ends with one `Finished`, whether it ended, failed or was left. Give each `Media` an ID of its own for this: without one, its address is the ID, with any token in it. `player.statistics()` has the same numbers while it plays, with the decoders, the bandwidth and the pictures that were dropped. `Xvp.setLogger` sends the log of the SDK where you want it.

## Controls of your own

The finished ones take your color, a way out, and lines and buttons of your app:

```kotlin
VideoPlayer(
    player,
    controls = { controls ->
        PlayerControls(
            player,
            controls,
            colors = PlayerColors(accent = Color(0xFFFF6B00)),
            navigation = { PlayerButton(R.drawable.back, "Back", onBack) },
            settings = listOf(PlayerSetting("Report a problem") { onReport(player.report()) }),
        )
    },
)
```

`input = PlayerInput(…)` sets how far a double tap goes, and switches gestures and keys on and off.

Or draw all of it. `controls.isVisible` comes and goes as the viewer expects it:

```kotlin
@Composable
fun FilmPlayer(player: XvpPlayer) {
    VideoPlayer(
        player,
        controls = { controls -> if (controls.isVisible) FilmBar(player, Modifier.align(Alignment.BottomCenter)) },
    )
}

@Composable
fun FilmBar(player: XvpPlayer, modifier: Modifier = Modifier) {
    val state by player.state.collectAsStateWithLifecycle()
    Row(modifier, verticalAlignment = Alignment.CenterVertically) {
        if (state.canPause) {
            PlayerButton(R.drawable.pause, "Pause", player::pause)
        } else {
            PlayerButton(R.drawable.play, "Play", player::play)
        }
        PlayerTimeline(rememberTimelineState(player), Modifier.weight(1f).height(48.dp))
    }
}
```

`controls = {}` shows none, for a feed or a background.

## Where the bytes come from

`Media.headers` go to the server of the media and to no other. For more, a `MediaLoader` sees each request. This one signs them, and reads files that your app has locked:

```kotlin
val loader = MediaLoader.System
    .preparing { request ->
        if (!request.uri.startsWith("https://media.example.com/")) return@preparing request
        if (request.wasRefused) tokens.refresh()
        request.copy(headers = request.headers + ("Authorization" to "Bearer ${tokens.current()}"))
    }
    .withBytes("vault") { uri -> vault.open(uri.removePrefix("vault:")) }

val player = XvpPlayer(context, loader = loader)
```

`MediaLoader.System` uses the HTTP stack of Android. If you know that a video comes soon, for example on the page about it, `Xvp.warmUp(context)` starts that stack, the engine and the search for decoders ahead of it, and returns at once.

To use the client of your app instead, such as OkHttp, answer the requests yourself:

```kotlin
class OkHttpLoader(private val client: OkHttpClient) : MediaLoader {
    override suspend fun load(request: MediaRequest, sink: MediaSink): Unit = coroutineScope {
        val call = client.newCall(request.toOkHttp())
        val watcher = launch(start = CoroutineStart.UNDISPATCHED) {
            try { awaitCancellation() } finally { call.cancel() }
        }
        call.execute().use { response ->
            sink.respond(response.code, response.headers.toMap(), response.request.url.toString())
            val buffer = ByteBuffer.allocate(64 * 1024)
            while (response.body.source().read(buffer) != -1) {
                buffer.flip()
                sink.write(buffer)
                buffer.clear()
            }
        }
        watcher.cancel()
    }

    private fun MediaRequest.toOkHttp(): Request {
        val builder = Request.Builder().url(uri)
        headers.forEach { (name, value) -> builder.header(name, value) }
        range?.let { builder.header("Range", "bytes=${it.first}-${it.last}") }
        if (isHeadOnly) builder.head()
        body?.let { builder.post(it.toRequestBody()) }
        return builder.build()
    }
}
```

## Watch without a network

With the artifact `xvp-android-downloads`, a viewer takes a film along: a file, or a stream on demand with HLS, DASH or Smooth Streaming, also with keys of AES-128. Let the `Application` own the downloads, and give their loader to your player:

```kotlin
class FilmApp : Application(), DownloadsHost {
    override val downloads by lazy { Downloads(this) }

    fun newPlayer() = XvpPlayer(this, loader = downloads.loader)
}
```

Name the `Application` in your manifest. Then this is all for a button, and whoever opens the same `Media` once it is there plays it from the disk:

```kotlin
downloads.add(film, DownloadOptions(maxHeight = 1080, audioLanguages = listOf("en", "fr")))
```

It goes on when the app is closed, and after a lost connection it takes up where it was. Only one quality is stored, and only the languages that you name, or else the sound that suits the languages of the device best. By itself it waits for a network that costs nothing, and a Wi-Fi without the internet counts as none. A list shows how far each one is:

```kotlin
downloads.items.value.map { download ->
    val percent = ((download.fraction ?: 0f) * 100).toInt()
    val text =
        when (val status = download.status) {
            DownloadStatus.Waiting -> "Waiting"
            DownloadStatus.Running -> "$percent %"
            DownloadStatus.Paused -> "Paused at $percent %"
            DownloadStatus.Done -> "On this device"
            is DownloadStatus.Failed -> status.error.userMessage(this)
        }
    "${download.media.title}: $text"
}
```

- `pause`, `resume` and `remove` take the ID of the `Media`. Calling `add` again with the same ID and a new address goes on with that, for example with a fresh token.
- What a player has open while its download ends stays on the network until it is opened again. Only a film in a file goes on from the disk by itself, unless its server says with a strong `ETag` that it is another one.
- After `remove`, a player that has it open from the disk can still play it to the end. The files go when it is done with them.
- From Android 14 on, this is a data transfer that the viewer has started, and before that a service in the foreground. The artifact brings both. Android wants the app to be open when one begins, and otherwise it begins the next time. If Android ends the process in between, half an hour or more can pass until it goes on by itself. Opening the app starts it again at once. Android also waits half a minute and longer if the network goes several times in a row.
- The notification with the progress needs `POST_NOTIFICATIONS` from Android 13 on. Ask for it when the viewer downloads something. Without it, the download goes on unseen.
- Subtitles and the artwork of the `Media` come last. A download is complete without them if their server is gone.
- A live stream, protected media and a full disk end in `XvpException.Download`. A film in a file needs a server that sends parts of it.
- An app that has a worker already can leave out `DownloadsHost` and call `downloads.run()` there.

## Test your app

`xvp-android-test` plays media on the clock of the test, without a device. Queue, state and commands are those of the real player.

```kotlin
@Test
fun theNextEpisodeBeginsByItself() = runTest {
    val simulation = PlayerSimulation(this) { SimulatedMedia(duration = 30.minutes) }
    val player = simulation.player
    player.play(listOf(Media("one"), Media("two")))

    advanceTimeBy(31.minutes)

    assertEquals("two", player.state.value.media?.id)
    assertTrue(player.position() in 58.seconds..61.seconds)
}
```

A simulation can also stall, lose its network, fail, be interrupted and show an ad. `checkMediaLoader` tries a loader of your own the way a player uses it, and `PreviewXvpPlayer` stands in for a player in the previews of Android Studio.

## Move from Media3

An app that uses Media3 today can move step by step. `player.asMedia3Player()` is a `Player` for its sessions, its screens and the libraries built on it, and `MediaItem.toMedia()` takes over what is described already.

## What it plays

|          | By itself                                                                                                                                 | With `xvp-android-ffmpeg`                  |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------ |
| Streams  | HLS, DASH and Smooth Streaming, live and on demand, and radio                                                                             |                                            |
| Files    | MP4, MOV, Matroska, WebM, MPEG transport and program streams, AVI, FLV, Ogg, WAV, AIFF, FLAC, MP3, AAC, AC-3, AMR                         | ASF and WMV, MXF, RealMedia, CAF …         |
| Decoders | All that the device has, and ours for AC-3, E-AC-3, MPEG-1, MPEG-2, MPEG-4 Part 2, Motion JPEG, MP1, MP2, FLAC, ALAC, ADPCM and plain PCM | DTS, TrueHD, ProRes, VC-1, Windows Media … |

If a decoder of the device breaks, the player takes the next one that fits. `MediaInspector` reads tracks, tags, pictures and playlists without playing anything, and `canPlay` says whether this device plays a MIME type.

The add-on is one more artifact and no code. The player asks it only for what nothing else here plays, and `Xvp.hasFfmpeg` says whether it is there. It contains FFmpeg under the LGPL 2.1 and dav1d under the BSD license, so read their terms before you give your app to others.

## What an app needs

| Artifact                | What it brings                                                           | It asks for                                  |
| ----------------------- | ------------------------------------------------------------------------ | -------------------------------------------- |
| `xvp-android`           | The player with its engine, and `XvpVideoView`                           | `compileSdk` 35, Android Gradle Plugin 8.6   |
| `xvp-android-ui`        | `VideoPlayer` and its parts for Compose, and `XvpPlayerView`             | The same, and brings Compose 1.11 or later   |
| `xvp-android-session`   | Sound in the background, the lock screen, headsets and cars              | The same as `xvp-android`                    |
| `xvp-android-downloads` | Films and streams on the device, to watch without a network              | The same as `xvp-android`                    |
| `xvp-android-media3`    | A player of Media3 that is an XVP player                                 | `compileSdk` 36, Android Gradle Plugin 8.9.1 |
| `xvp-android-ffmpeg`    | Rare formats                                                             | The same as `xvp-android`                    |
| `xvp-android-test`      | The simulated player and the check for loaders, for `testImplementation` | The same as `xvp-android`                    |

All of them need Kotlin 2.2 or later. They run on Android 8.0 (API 26) and later, on `arm64-v8a` and `x86_64`.

The engine is a native library of about 2.7 MB for ARM and 3.1 MB for x86, or 1.6 MB to download. The add-on has 9 and 13 MB, or 4.5 and 5.2 MB to download. An app bundle brings each device only its own. Name these two systems in your app, because other libraries bring more, and then a device with 32 bits could install an app that plays nothing:

```kts
android { defaultConfig { ndk { abiFilters += listOf("arm64-v8a", "x86_64") } } }
```

`xvp-android` asks for the permissions `INTERNET` and `ACCESS_NETWORK_STATE`. `xvp-android-session` adds `FOREGROUND_SERVICE` and `FOREGROUND_SERVICE_MEDIA_PLAYBACK`, and `xvp-android-downloads` adds `FOREGROUND_SERVICE`, `POST_NOTIFICATIONS`, `RECEIVE_BOOT_COMPLETED`, `RUN_USER_INITIATED_JOBS` and `WAKE_LOCK`. The rules for R8 come with the artifacts.

## Not there yet

- Protected media (Widevine). HLS with keys of AES-128 plays.
- 32-bit systems, as some televisions and streaming sticks have.
- Casting.
- Proof on real devices. So far it has been tested on emulators, which decode on a computer.

## Privacy

XVP collects nothing and tracks nobody. It sends nothing but the requests for the media that you open.

On newer devices, the HTTP stack of Android keeps the names of the servers in the cache folder of your app, to connect sooner the next time. It keeps no media and no address of a video. With `loader = MediaLoader.Private`, a player leaves nothing there.

## More

- [Building the package](docs/building.md): for development, for a release, and its tests
- [The example app](../../apps/android/README.md)
- [Architecture](../../ARCHITECTURE.md#android)
