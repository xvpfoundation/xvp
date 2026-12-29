# XVP for Android

The example player on the [Android SDK](../../packages/xvp-android/README.md): a film in the app, files, links and streams, on phones, tablets, foldables and TVs. It has one activity, uses Compose, and calls nothing but the public API. Copy from it what you need.

## Run it

[Install the tools](../../packages/xvp-android/docs/building.md#what-you-need), connect a device or start an emulator, and run this from the root of the repository:

```sh
gradle -p packages/xvp-android :player:installDebug
adb shell am start -n com.xvpfoundation.xvp.android/.MainActivity
```

In Android Studio, open [packages/xvp-android](../../packages/xvp-android/) and choose `:player`.

Then tap Night Signal, and try this:

- Turn the device, or tap the button for the full screen.
- Go to the home screen while the film plays. It goes on in a small window. With "Sound in the background" only the sound goes on, with buttons in the notification.
- Pick a chapter, another sound or subtitles below the film. "Add subtitles" takes a file of your own.
- In "Subtitles", choose a second language to see both at once. "Subtitle delay" moves both earlier or later. With TalkBack on, "Read subtitles aloud" reads new lines of the first language.
- Close the film. Home shows it with its position, and it goes on from there.
- Open an address with "Download" below the film. Home lists it, and it then plays in flight mode, too.
- Open a video in another app, or share a link to one, and choose "Play with XVP".

## Where to find what

| File                                                                          | Shows                                                                |
| ----------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| [PlayerScreen](src/main/kotlin/com/xvpfoundation/xvp/android/PlayerScreen.kt) | What plays and where: the player, the small window, sound without it |
| [Controls](src/main/kotlin/com/xvpfoundation/xvp/android/Controls.kt)         | The controls of the SDK with buttons of your own in their slots      |
| [Fullscreen](src/main/kotlin/com/xvpfoundation/xvp/android/Fullscreen.kt)     | What the window has to do, and one layout for all sizes              |
| [Details](src/main/kotlin/com/xvpfoundation/xvp/android/Details.kt)           | Your own UI on the state of the player: chapters, tracks, statistics |
| [Files](src/main/kotlin/com/xvpfoundation/xvp/android/Files.kt)               | How the viewer picks a film, or subtitles for it                     |
| [Downloads](src/main/kotlin/com/xvpfoundation/xvp/android/Downloads.kt)       | A button and a list for watching without a network                   |
| [Library](src/main/kotlin/com/xvpfoundation/xvp/android/Library.kt)           | What was played last: a `ResumeStore` that also feeds a list         |
| [Sources](src/main/kotlin/com/xvpfoundation/xvp/android/Sources.kt)           | Files and links from other apps, addresses, playlists                |
| [App](src/main/kotlin/com/xvpfoundation/xvp/android/App.kt)                   | Two screens with predictive back, and what survives a restart        |
| [HomeScreen](src/main/kotlin/com/xvpfoundation/xvp/android/HomeScreen.kt)     | Pictures out of films with `MediaInspector`                          |
| [Theme](src/main/kotlin/com/xvpfoundation/xvp/android/Theme.kt)               | A small theme without Material, which also shows the focus on a TV   |

The smallest player needs none of this:

```kotlin
val player = retainXvpPlayer(Media("https://example.com/film.mp4"), playing = true)
VideoPlayer(player, Modifier.fillMaxWidth())
```

## Test streams

Debug builds list three streams that your computer serves. Start them in one terminal, and let the device reach them from another:

```sh
npm run streams
adb reverse tcp:5184 tcp:5184
```

Android lets an app use HTTP without encryption only if it asks for that. This one does, in its [network security configuration](src/main/res/xml/network.xml), because viewers open any address with it. An app that plays its own videos better names [the few servers that need it](https://developer.android.com/privacy-and-security/security-config), or none.

## Test it

```sh
gradle -p packages/xvp-android :player:testDebugUnitTest         # on the computer, with a simulated engine
gradle -p packages/xvp-android :player:connectedDebugAndroidTest # on a device, with the real one
```

The first ones also draw every screen in light, dark, tablet and TV size. Set `XVP_SCREENSHOTS` to a folder to look at them.
