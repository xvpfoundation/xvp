import SwiftUI
import XVP

/// The menu bar. Its menus act on the film in front, and what makes no sense now is gray.
struct PlayerCommands: Commands {
  var body: some Commands {
    CommandGroup(replacing: .appInfo) {
      Button(String(localized: .macAboutXvp)) { Windows.shared.show(.about) }
    }
    CommandGroup(replacing: .newItem) { OpenItems() }
    CommandGroup(after: .saveItem) { FileItems(session: Windows.shared.front) }
    CommandGroup(after: .pasteboard) {
      EditItems(session: Windows.shared.front)
      if let session = Windows.shared.front, !Windows.shared.welcomeIsKey {
        Button(String(localized: .macFindALine), systemImage: "magnifyingglass") {
          session.panel = .subtitles
          session.wantsLineSearch = true
        }
        .keyboardShortcut("f")
        .disabled(
          !session.canSeek || session.lines.isEmpty || Windows.shared.keyWindow == nil
            || Windows.shared.keyWindow !== session.window?.window)
      } else {
        Button(String(localized: .macFindInRecents), systemImage: "magnifyingglass") {
          NotificationCenter.default.post(name: .focusHistory, object: nil)
        }
        .keyboardShortcut("f").disabled(
          !Windows.shared.welcomeIsKey || Windows.shared.privateWelcome
            || !Preferences.shared.remembersHistory || History.shared.entries.isEmpty)
      }
    }
    CommandGroup(replacing: .toolbar) { ViewItems(session: Windows.shared.front) }
    CommandMenu(String(localized: .macPlayback)) { PlaybackItems(session: Windows.shared.front) }
    CommandMenu(String(localized: .macVideo)) { VideoItems(session: Windows.shared.front) }
    CommandMenu(String(localized: .macAudio)) { AudioItems(session: Windows.shared.front) }
    CommandMenu(String(localized: .macSubtitles)) {
      SubtitleMenuItems(session: Windows.shared.front)
    }
    CommandGroup(after: .windowSize) { WindowItems(session: Windows.shared.front) }
    CommandGroup(replacing: .help) {
      Button(String(localized: .macKeyboardShortcuts), systemImage: "keyboard") {
        Windows.shared.show(.shortcuts)
      }
      .keyboardShortcut("?")
    }
  }
}

// MARK: File

private struct OpenItems: View {
  var body: some View {
    Button(String(localized: .macNewPrivateWindow), systemImage: "hand.raised") {
      Windows.shared.showPrivateWelcome()
    }
    .keyboardShortcut("n", modifiers: [.command, .shift])
    Button(String(localized: .macOpenDialog), systemImage: "folder") {
      Task { await Windows.shared.pickFiles() }
    }
    .keyboardShortcut("o")
    Button(String(localized: .macLocationDialog), systemImage: "link") {
      Windows.shared.address(privately: Windows.shared.openPrivately)
    }
    .keyboardShortcut("l")
    if let session = Windows.shared.front, !Windows.shared.welcomeIsKey {
      SaveSessionItems(session: session)
    }
    if Preferences.shared.remembersHistory && !Windows.shared.openPrivately {
      RecentItems(history: .shared)
    }
  }
}

private struct RecentItems: View {
  let history: History

  var body: some View {
    let entries = Array(history.entries.prefix(15))
    Menu(String(localized: .macOpenRecent), systemImage: "clock") {
      ForEach(entries) { entry in
        Button(entry.title) { Task { await Windows.shared.open(entry) } }
      }
      Divider()
      Button(String(localized: .macClearHistoryDialog)) {
        Task { await Windows.shared.confirmForgetAll() }
      }.disabled(entries.isEmpty)
    }
  }
}

private struct FileItems: View {
  let session: Session?

  var body: some View {
    let isFile = session?.url?.isFileURL == true
    let hasPicture = session?.player.pictureSize != nil
    Divider()
    Button(String(localized: .macSavePicture), systemImage: "square.and.arrow.down") {
      Task { await session?.savePicture() }
    }
    .keyboardShortcut("s").disabled(!hasPicture)
    ShowInFinderButton { session?.showInFinder() }
      .keyboardShortcut("r", modifiers: [.command, .shift]).disabled(!isFile)
    if let url = session?.url, isFile {
      ShareLink(item: url)
    } else {
      Button(String(localized: .macShare), systemImage: "square.and.arrow.up") {}.disabled(true)
    }
    if let session, hasPicture {
      SharePicture(session: session)
    } else {
      Button(String(localized: .macSharePicture), systemImage: "square.and.arrow.up") {}.disabled(
        true)
    }
  }
}

private struct EditItems: View {
  let session: Session?

  var body: some View {
    Divider()
    Button(String(localized: .macCopyPicture), systemImage: "photo.on.rectangle") {
      Task { await session?.copyPicture() }
    }
    .keyboardShortcut("c", modifiers: [.command, .option])
    .disabled(session?.player.pictureSize == nil)
  }
}

// MARK: View

private struct ViewItems: View {
  let session: Session?

  var body: some View {
    ForEach(Array(Session.Panel.allCases.enumerated()), id: \.element) { index, panel in
      Button(
        session?.panel == panel
          ? String(localized: .macHidePanel(panel.title))
          : String(localized: .macShowPanel(panel.title)),
        systemImage: panel.symbol
      ) {
        session?.toggle(panel)
      }
      .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: [.command, .option])
    }
    .disabled(session == nil)
    Divider()
    if let session, session.isMusic {
      Button(
        String(localized: session.isMiniPlayer ? .macReturnToWindow : .macMiniPlayer),
        systemImage: session.isMiniPlayer
          ? "arrow.up.left.and.arrow.down.right" : "arrow.down.right.and.arrow.up.left"
      ) {
        session.window?.toggleMiniPlayer()
      }.disabled(session.isFullScreen)
    }
    Toggle(
      String(localized: .macPlaybackStatistics), systemImage: "chart.bar",
      isOn: Binding {
        session?.showsStatistics ?? false
      } set: {
        session?.showsStatistics = $0
      }
    )
    .disabled(session == nil || session?.isMusic == true)
    Toggle(
      String(localized: .macFloatOnTop), systemImage: "pin",
      isOn: Binding {
        session?.floats ?? false
      } set: { _ in
        session?.toggleFloating()
      }
    )
    .keyboardShortcut("t", modifiers: [.command, .control]).disabled(
      session == nil || session?.isMiniPlayer == true)
    Divider()
  }
}

// MARK: Playback

private struct PlaybackItems: View {
  let session: Session?

  var body: some View {
    TransportItems(session: session)
    Divider()
    PlaceItems(session: session)
    if let session {
      Button(String(localized: .macBookmarkDialog), systemImage: "bookmark") {
        session.beginMarker()
      }
      .keyboardShortcut("b").disabled(!session.canMark)
      if !session.markers.isEmpty {
        Menu(String(localized: .macBookmarks)) {
          ForEach(session.markers) { marker in
            Button(marker.name) { session.seek(to: marker.time) }
          }
        }
      }
    }
    Divider()
    SpeedMenu(session: session)
    Menu(String(localized: .macSleepTimer), systemImage: "moon") {
      if let session { SleepItems(session: session) }
    }
    .disabled(session == nil)
    Divider()
    ListItems(session: session)
  }
}

private struct TransportItems: View {
  let session: Session?

  var body: some View {
    let canSeek = session?.canSeek == true
    let skip = session?.preferences.skip ?? 10
    let isPlaying = session?.isPlaying == true
    Button(
      isPlaying ? String(localized: .macPause) : String(localized: .macPlay),
      systemImage: isPlaying ? "pause" : "play"
    ) {
      session?.togglePlayback()
    }
    .disabled(session == nil)
    Button(String(localized: .macSkipForward(skip)), systemImage: "goforward.\(skip)") {
      session?.skip(forward: true)
    }
    .disabled(!canSeek)
    Button(String(localized: .macSkipBackward(skip)), systemImage: "gobackward.\(skip)") {
      session?.skip(forward: false)
    }
    .disabled(!canSeek)
    Button(String(localized: .macNextFrame), systemImage: "forward.frame") {
      session?.step(forward: true)
    }
    .disabled(session?.player.canStep != true)
    Button(String(localized: .macPreviousFrame), systemImage: "backward.frame") {
      session?.step(forward: false)
    }
    .disabled(session?.player.canStep != true)
  }
}

private struct PlaceItems: View {
  let session: Session?

  var body: some View {
    let canSeek = session?.canSeek == true
    let hasChapters = session?.chapters.isEmpty == false
    Button(String(localized: .macTimeDialog), systemImage: "clock") { session?.asksForTime = true }
      .keyboardShortcut("j").disabled(!canSeek)
    Button(String(localized: .macBackToPreviousPosition)) { session?.goBack() }
      .keyboardShortcut("j", modifiers: [.command, .option]).disabled(session?.canGoBack != true)
    Button(String(localized: .macGoToBeginning)) { session?.seek(toShare: 0) }.disabled(!canSeek)
    if session?.player.timeline?.isLive == true {
      Button(String(localized: .macGoLive), systemImage: "dot.radiowaves.left.and.right") {
        session?.player.seekToLive()
      }
    }
    Button(String(localized: .macNextChapter)) { session?.goToChapter(forward: true) }
      .keyboardShortcut(.rightArrow, modifiers: [.command, .shift]).disabled(!hasChapters)
    Button(String(localized: .macPreviousChapter)) { session?.goToChapter(forward: false) }
      .keyboardShortcut(.leftArrow, modifiers: [.command, .shift]).disabled(!hasChapters)
    Button(session?.loopTitle ?? String(localized: .macSetLoopStart), systemImage: "repeat") {
      session?.markLoop()
    }
    .keyboardShortcut("l", modifiers: [.command, .shift])
    .disabled(!canSeek || session?.canRepeatItem != true)
  }
}

private struct SpeedMenu: View {
  let session: Session?

  var body: some View {
    Menu(String(localized: .macPlaybackSpeed), systemImage: "gauge.with.dots.needle.67percent") {
      if let session { SpeedItems(session: session) }
      Divider()
      Button(String(localized: .macFaster)) { session?.changeSpeed(faster: true) }.keyboardShortcut(
        "]")
      Button(String(localized: .macSlower)) { session?.changeSpeed(faster: false) }
        .keyboardShortcut("[")
    }
    // What is sent right now cannot be had any faster.
    .disabled(session == nil || session?.isBroadcast == true)
  }
}

private struct ListItems: View {
  let session: Session?

  var body: some View {
    Button(String(localized: .macPlayNext), systemImage: "forward.end") { session?.playNext() }
      .keyboardShortcut(.rightArrow)
      .disabled(session?.queue.hasNext != true)
    Button(String(localized: .macPlayPrevious), systemImage: "backward.end") {
      session?.playPrevious()
    }
    .keyboardShortcut(.leftArrow)
    .disabled(session?.queue.hasPrevious != true)
    Group {
      Toggle(String(localized: .macRepeatThisFile), isOn: repeats(.one))
        .keyboardShortcut("l", modifiers: [.command, .option])
        .disabled(session?.canRepeatItem != true)
      Toggle(String(localized: .macRepeatThePlaylist), isOn: repeats(.all))
    }
    .disabled(session == nil)
  }

  private func repeats(_ mode: PlaybackQueue.Repetition) -> Binding<Bool> {
    Binding {
      session?.queue.repetition == mode
    } set: {
      session?.queue.repetition = $0 ? mode : .off
    }
  }
}

// MARK: Video, audio and subtitles

private struct VideoItems: View {
  let session: Session?

  var body: some View {
    let hasPicture = session?.player.pictureSize != nil
    Group {
      Picker(
        String(localized: .macShape), systemImage: "aspectratio",
        selection: picture(\.shape, .original)
      ) {
        ForEach(PictureSettings.Shape.allCases) { Text($0.title).tag($0) }
      }
      Button(String(localized: .macTurnRight), systemImage: "rotate.right") {
        session?.turn(clockwise: true)
      }
      .keyboardShortcut("r", modifiers: [.command, .option])
      Button(String(localized: .macTurnLeft), systemImage: "rotate.left") {
        session?.turn(clockwise: false)
      }
      .keyboardShortcut("r", modifiers: [.command, .option, .shift])
      Toggle(
        String(localized: .macMirror), systemImage: "arrow.left.and.right",
        isOn: picture(\.isMirrored, false))
      Toggle(
        String(localized: .macFillTheWindow), systemImage: "arrow.up.left.and.arrow.down.right",
        isOn: picture(\.fills, false))
      Button(String(localized: .macResetPicture), systemImage: "arrow.counterclockwise") {
        session?.picture = PictureSettings()
      }
      .disabled(session?.picture == PictureSettings())
    }
    .disabled(!hasPicture)
    Divider()
    PictureInPictureButton(session: session)
      .keyboardShortcut("p", modifiers: [.command, .control])

  }

  private func picture<Value>(
    _ path: WritableKeyPath<PictureSettings, Value>, _ standard: Value
  ) -> Binding<Value> {
    Binding {
      session?.picture[keyPath: path] ?? standard
    } set: {
      session?.picture[keyPath: path] = $0
    }
  }
}

private struct AudioItems: View {
  let session: Session?

  var body: some View {
    Button(String(localized: .macLouder), systemImage: "speaker.wave.3") {
      session?.changeVolume(by: 0.1)
    }
    .keyboardShortcut(.upArrow).disabled(session == nil)
    Button(String(localized: .macQuieter), systemImage: "speaker.wave.1") {
      session?.changeVolume(by: -0.1)
    }
    .keyboardShortcut(.downArrow).disabled(session == nil)
    Button(
      session?.isSilent == true ? String(localized: .macTurnSoundOn) : String(localized: .macMute),
      systemImage: session?.isSilent == true ? "speaker.wave.2" : "speaker.slash"
    ) { session?.toggleMute() }
    .keyboardShortcut("m", modifiers: [.command, .shift]).disabled(session == nil)
    if let session, !session.player.audioTracks.isEmpty {
      Divider()
      SoundItems(player: session.player)
    }
    Divider()
    Button(String(localized: .macEqualizerAndOutput), systemImage: "slider.horizontal.3") {
      session?.panel = .audio
    }.disabled(
      session == nil)
  }
}

private struct SubtitleMenuItems: View {
  let session: Session?

  var body: some View {
    let isShown = session?.player.selectedSubtitleTrack != nil
    if let session {
      SubtitleItems(session: session).labelsHidden()
    } else {
      Button(String(localized: .macAddSubtitles), systemImage: "plus.bubble") {}.disabled(true)
    }
    Button(String(localized: .macTranslateSubtitle), systemImage: "translate") {
      session?.translateSubtitles()
    }
    .disabled(session?.subtitleText == nil)
    Divider()
    Button(String(localized: .macShowLater)) { session?.changeSubtitleDelay(by: 0.1) }
      .keyboardShortcut("x", modifiers: [.command, .option]).disabled(!isShown)
    Button(String(localized: .macShowEarlier)) { session?.changeSubtitleDelay(by: -0.1) }
      .keyboardShortcut("z", modifiers: [.command, .option]).disabled(!isShown)
    Button(String(localized: .macLarger)) {
      change { $0.size = min($0.size + 0.1, SubtitleLook.sizes.upperBound) }
    }
    .keyboardShortcut("=", modifiers: [.command, .option]).disabled(!isShown)
    Button(String(localized: .macSmaller)) {
      change { $0.size = max($0.size - 0.1, SubtitleLook.sizes.lowerBound) }
    }
    .keyboardShortcut("-", modifiers: [.command, .option]).disabled(!isShown)
  }

  private func change(_ edit: (inout SubtitleLook) -> Void) {
    if let session { edit(&session.preferences.subtitles) }
  }
}

// MARK: Window

private struct WindowItems: View {
  let session: Session?

  var body: some View {
    Divider()
    Group {
      Group {
        Button(String(localized: .macHalfSize)) { session?.window?.resize(to: .half) }
          .keyboardShortcut("0")
        Button(String(localized: .macActualSize)) { session?.window?.resize(to: .actual) }
          .keyboardShortcut("1")
        Button(String(localized: .macDoubleSize)) { session?.window?.resize(to: .double) }
          .keyboardShortcut("2")
        Button(
          String(localized: .macFitToScreen), systemImage: "arrow.up.left.and.arrow.down.right"
        ) { session?.window?.resize(to: .fit) }
        .keyboardShortcut("3")
      }
      // The window of a song has no size that its content asks for.
      .disabled(session?.player.pictureSize == nil)
      Button(String(localized: .macIncreaseSize)) { session?.window?.resize(to: .larger) }
        .keyboardShortcut("+")
      Button(String(localized: .macDecreaseSize)) { session?.window?.resize(to: .smaller) }
        .keyboardShortcut("-")
    }
    .disabled(session == nil || session?.isFullScreen == true || session?.isMiniPlayer == true)
    Divider()
    Button(String(localized: .macInspector), systemImage: "info.circle") {
      Windows.shared.toggleInspector()
    }.keyboardShortcut(
      "i")
    Button(String(localized: .macWelcomeToXvp)) { Windows.shared.show(.welcome) }
      .keyboardShortcut("1", modifiers: [.command, .shift])
  }
}

struct SleepItems: View {
  let session: Session

  var body: some View {
    if let remaining = session.secondsUntilSleep {
      Button(
        String(localized: .macCancelTimer(Timecode.text(remaining))), systemImage: "xmark.circle"
      ) { session.setSleep(nil) }
      Divider()
    }
    ForEach([15, 30, 45, 60, 90], id: \.self) { minutes in
      Button(Duration.seconds(minutes * 60).formatted(.units(allowed: [.minutes], width: .wide))) {
        session.setSleep(.after(Double(minutes * 60)))
      }
    }
    if !session.player.isLive, session.player.duration != nil {
      Divider()
      if let chapter = session.player.info.chapter(at: session.player.currentTime) {
        Button(String(localized: .macEndOfChapter)) { session.setSleep(.chapter(chapter.end)) }
      }
      Button(String(localized: .macEndOfItem)) { session.setSleep(.item) }
    }
  }
}
