import SwiftUI
import XVP

/// The menu bar. Its menus act on the film in front, and what makes no sense now is gray.
struct PlayerCommands: Commands {
  var body: some Commands {
    CommandGroup(replacing: .newItem) { OpenItems() }
    CommandGroup(after: .saveItem) { FileItems(session: Windows.shared.front) }
    CommandGroup(after: .pasteboard) { EditItems(session: Windows.shared.front) }
    CommandGroup(replacing: .toolbar) { ViewItems(session: Windows.shared.front) }
    CommandMenu("Playback") { PlaybackItems(session: Windows.shared.front) }
    CommandMenu("Video") { VideoItems(session: Windows.shared.front) }
    CommandMenu("Audio") { AudioItems(session: Windows.shared.front) }
    CommandMenu("Subtitles") { SubtitleMenuItems(session: Windows.shared.front) }
    CommandGroup(after: .windowSize) { WindowItems(session: Windows.shared.front) }
    CommandGroup(replacing: .help) {
      Button("Keyboard Shortcuts") { Windows.shared.show(.shortcuts) }
        .keyboardShortcut("?")
    }
  }
}

// MARK: File

private struct OpenItems: View {
  var body: some View {
    Button("Open…", systemImage: "folder") { Task { await Windows.shared.pickFiles() } }
      .keyboardShortcut("o")
    Button("Open Location…", systemImage: "link") { Windows.shared.show(.address) }
      .keyboardShortcut("l")
    RecentItems(history: .shared)
  }
}

private struct RecentItems: View {
  let history: History

  var body: some View {
    let entries = Array(history.entries.prefix(15))
    Menu("Open Recent", systemImage: "clock") {
      ForEach(entries) { entry in
        Button(entry.title) { Task { await Windows.shared.open(entry) } }
      }
      Divider()
      Button("Clear Menu") { Windows.shared.forgetAll() }.disabled(entries.isEmpty)
    }
  }
}

private struct FileItems: View {
  let session: Session?

  var body: some View {
    let isFile = session?.url?.isFileURL == true
    let hasPicture = session?.player.pictureSize != nil
    Divider()
    Button("Save Picture", systemImage: "square.and.arrow.down") {
      Task { await session?.savePicture() }
    }
    .keyboardShortcut("s").disabled(!hasPicture)
    Button("Show in Finder", systemImage: "finder") { session?.showInFinder() }
      .keyboardShortcut("r", modifiers: [.command, .shift]).disabled(!isFile)
    if let url = session?.url, isFile {
      ShareLink(item: url)
    } else {
      Button("Share…", systemImage: "square.and.arrow.up") {}.disabled(true)
    }
    if let session, hasPicture {
      SharePicture(session: session)
    } else {
      Button("Share Picture…", systemImage: "square.and.arrow.up") {}.disabled(true)
    }
  }
}

private struct EditItems: View {
  let session: Session?

  var body: some View {
    Divider()
    Button("Copy Picture", systemImage: "photo.on.rectangle") {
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
      Button("\(session?.panel == panel ? "Hide" : "Show") \(panel.title) Panel") {
        session?.toggle(panel)
      }
      .keyboardShortcut(KeyEquivalent(Character("\(index + 1)")), modifiers: [.command, .option])
    }
    .disabled(session == nil)
    Divider()
    Toggle(
      "Float on Top",
      isOn: Binding {
        session?.floats ?? false
      } set: { _ in
        session?.toggleFloating()
      }
    )
    .keyboardShortcut("t", modifiers: [.command, .control]).disabled(session == nil)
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
    Divider()
    SpeedMenu(session: session)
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
    Button(isPlaying ? "Pause" : "Play", systemImage: isPlaying ? "pause" : "play") {
      session?.togglePlayback()
    }
    .disabled(session == nil)
    Button("Forward \(skip) Seconds", systemImage: "goforward.\(skip)") {
      session?.skip(forward: true)
    }
    .disabled(!canSeek)
    Button("Back \(skip) Seconds", systemImage: "gobackward.\(skip)") {
      session?.skip(forward: false)
    }
    .disabled(!canSeek)
    Button("Next Frame", systemImage: "forward.frame") { session?.step(forward: true) }
      .disabled(session?.player.canStep != true)
    Button("Previous Frame", systemImage: "backward.frame") { session?.step(forward: false) }
      .disabled(session?.player.canStep != true)
  }
}

private struct PlaceItems: View {
  let session: Session?

  var body: some View {
    let canSeek = session?.canSeek == true
    let hasChapters = session?.chapters.isEmpty == false
    Button("Go to Time…") { session?.asksForTime = true }
      .keyboardShortcut("j").disabled(!canSeek)
    Button("Go to Beginning") { session?.seek(toShare: 0) }.disabled(!canSeek)
    if session?.player.timeline?.isLive == true {
      Button("Go Live") { session?.player.seekToLive() }
    }
    Button("Next Chapter") { session?.goToChapter(forward: true) }
      .keyboardShortcut(.rightArrow, modifiers: [.command, .shift]).disabled(!hasChapters)
    Button("Previous Chapter") { session?.goToChapter(forward: false) }
      .keyboardShortcut(.leftArrow, modifiers: [.command, .shift]).disabled(!hasChapters)
    Button(session?.loopTitle ?? "Set Loop Start") { session?.markLoop() }
      .keyboardShortcut("l", modifiers: [.command, .shift]).disabled(!canSeek)
  }
}

private struct SpeedMenu: View {
  let session: Session?

  var body: some View {
    Menu("Playback Speed") {
      if let session { SpeedItems(session: session) }
      Divider()
      Button("Faster") { session?.changeSpeed(faster: true) }.keyboardShortcut("]")
      Button("Slower") { session?.changeSpeed(faster: false) }.keyboardShortcut("[")
    }
    // What is sent right now cannot be had any faster.
    .disabled(session == nil || session?.isBroadcast == true)
  }
}

private struct ListItems: View {
  let session: Session?

  var body: some View {
    Button("Play Next") { session?.playNext() }
      .keyboardShortcut(.rightArrow)
      .disabled(session?.queue.hasNext != true)
    Button("Play Previous") { session?.playPrevious() }
      .keyboardShortcut(.leftArrow)
      .disabled(session?.queue.hasPrevious != true)
    Group {
      Toggle("Repeat This File", isOn: repeats(.one))
        .keyboardShortcut("l", modifiers: [.command, .option])
      Toggle("Repeat the Playlist", isOn: repeats(.all))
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
      Picker("Shape", systemImage: "aspectratio", selection: picture(\.shape, .original)) {
        ForEach(PictureSettings.Shape.allCases) { Text($0.rawValue).tag($0) }
      }
      Button("Turn Right", systemImage: "rotate.right") { session?.turn(clockwise: true) }
        .keyboardShortcut("r", modifiers: [.command, .option])
      Button("Turn Left", systemImage: "rotate.left") { session?.turn(clockwise: false) }
        .keyboardShortcut("r", modifiers: [.command, .option, .shift])
      Toggle("Mirror", systemImage: "arrow.left.and.right", isOn: picture(\.isMirrored, false))
      Toggle(
        "Fill the Window", systemImage: "arrow.up.left.and.arrow.down.right",
        isOn: picture(\.fills, false))
      Button("Reset Picture", systemImage: "arrow.counterclockwise") {
        session?.picture = PictureSettings()
      }
      .disabled(session?.picture == PictureSettings())
    }
    .disabled(!hasPicture)
    Divider()
    PictureInPictureButton(window: session?.player.pictureInPicture)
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
    Button("Louder") { session?.changeVolume(by: 0.1) }
      .keyboardShortcut(.upArrow).disabled(session == nil)
    Button("Quieter") { session?.changeVolume(by: -0.1) }
      .keyboardShortcut(.downArrow).disabled(session == nil)
    Button(session?.isSilent == true ? "Turn Sound On" : "Mute") { session?.toggleMute() }
      .keyboardShortcut("m", modifiers: [.command, .shift]).disabled(session == nil)
    if let session, !session.player.audioTracks.isEmpty {
      Divider()
      SoundItems(player: session.player)
    }
    Divider()
    Button("Equalizer and Output…") { session?.panel = .audio }.disabled(session == nil)
  }
}

private struct SubtitleMenuItems: View {
  let session: Session?

  var body: some View {
    let isShown = session?.player.selectedSubtitleTrack != nil
    if let session {
      SubtitleItems(session: session).labelsHidden()
    } else {
      Button("Add Subtitles…") {}.disabled(true)
    }
    Button("Translate Subtitle") { session?.translateSubtitles() }
      .disabled(session?.subtitleText == nil)
    Divider()
    Button("Show Later") { session?.changeSubtitleDelay(by: 0.1) }
      .keyboardShortcut("x", modifiers: [.command, .option]).disabled(!isShown)
    Button("Show Earlier") { session?.changeSubtitleDelay(by: -0.1) }
      .keyboardShortcut("z", modifiers: [.command, .option]).disabled(!isShown)
    Button("Larger") { change { $0.size = min($0.size + 0.1, SubtitleLook.sizes.upperBound) } }
      .keyboardShortcut("=", modifiers: [.command, .option]).disabled(!isShown)
    Button("Smaller") { change { $0.size = max($0.size - 0.1, SubtitleLook.sizes.lowerBound) } }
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
        Button("Half Size") { session?.window?.resize(to: .half) }.keyboardShortcut("0")
        Button("Actual Size") { session?.window?.resize(to: .actual) }.keyboardShortcut("1")
        Button("Double Size") { session?.window?.resize(to: .double) }.keyboardShortcut("2")
        Button("Fit to Screen") { session?.window?.resize(to: .fit) }.keyboardShortcut("3")
      }
      // The window of a song has no size that its content asks for.
      .disabled(session?.player.pictureSize == nil)
      Button("Increase Size") { session?.window?.resize(to: .larger) }.keyboardShortcut("+")
      Button("Decrease Size") { session?.window?.resize(to: .smaller) }.keyboardShortcut("-")
    }
    .disabled(session == nil || session?.isFullScreen == true)
    Divider()
    Button("Inspector") { Windows.shared.toggleInspector() }.keyboardShortcut("i")
    Button("Welcome to XVP") { Windows.shared.show(.welcome) }
      .keyboardShortcut("1", modifiers: [.command, .shift])
  }
}
