import SwiftUI
import XVP

/// Subtitles and languages, for the menu bar and the controls.
struct LanguageItems: View {
  let session: Session

  var body: some View {
    SubtitleItems(session: session)
    if session.player.audioTracks.count > 1 { SoundItems(player: session.player) }
  }
}

struct SubtitleItems: View {
  let session: Session

  var body: some View {
    let player = session.player
    Picker(
      "Subtitles",
      selection: Binding {
        player.selectedSubtitleTrack?.id
      } set: { id in
        session.choose(subtitles: player.subtitleTracks.first { $0.id == id }, quietly: true)
      }
    ) {
      Text("Off").tag(MediaTrack.ID?.none)
      ForEach(player.subtitleTracks) { Text($0.name).tag(Optional($0.id)) }
    }
    .pickerStyle(.inline)
    Button("Add Subtitles…") { Task { await session.pickSubtitles() } }
  }
}

struct SoundItems: View {
  let player: Player

  var body: some View {
    Picker(
      "Sound",
      selection: Binding {
        player.selectedAudioTrack?.id
      } set: { id in
        player.selectedAudioTrack = player.audioTracks.first { $0.id == id }
      }
    ) {
      ForEach(player.audioTracks) { Text($0.name).tag(Optional($0.id)) }
    }
    .pickerStyle(.inline)
  }
}

struct SpeedItems: View {
  let session: Session

  var body: some View {
    Picker(
      "Playback Speed",
      selection: Binding {
        session.player.rate
      } set: {
        session.setSpeed($0, quietly: true)
      }
    ) {
      ForEach(Session.speeds.filter { $0 <= 2 }, id: \.self) {
        Text(Session.name(ofSpeed: $0)).tag($0)
      }
      if !Session.speeds.filter({ $0 <= 2 }).contains(session.player.rate) {
        Text(Session.name(ofSpeed: session.player.rate)).tag(session.player.rate)
      }
    }
    .pickerStyle(.inline).labelsHidden()
  }
}

/// Starts or ends Picture in Picture. A small window that is there can always be ended, also
/// while the next film has no picture yet.
struct PictureInPictureButton: View {
  let window: PictureInPicture?

  var body: some View {
    let isActive = window?.isActive == true
    Button(
      isActive ? "Exit Picture in Picture" : "Picture in Picture",
      systemImage: isActive ? "pip.exit" : "pip.enter"
    ) { window?.toggle() }
    .disabled(window?.isPossible != true && !isActive)
    .help(
      isActive
        ? "Bring the picture back into this window"
        : "Show the picture in a small window above all others")
  }
}

struct SharePicture: View {
  let session: Session

  var body: some View {
    ShareLink(
      "Share Picture…", item: SharedPicture { try await session.pictureToShare() },
      preview: SharePreview("Picture of “\(session.title)”"))
  }
}

/// What a click with the right button on the picture shows. It is short, and has only what
/// makes sense now.
struct ContextMenu: View {
  let session: Session

  var body: some View {
    let player = session.player
    Button(
      session.isPlaying ? "Pause" : "Play", systemImage: session.isPlaying ? "pause" : "play"
    ) { session.togglePlayback() }
    if session.queue.hasNext {
      Button("Play Next", systemImage: "forward.end") { session.playNext() }
    }
    Divider()
    Menu("Subtitles") { SubtitleItems(session: session).labelsHidden() }
    if session.subtitleText != nil {
      Button("Translate Subtitle") { session.translateSubtitles() }
    }
    if player.audioTracks.count > 1 { Menu("Sound") { SoundItems(player: player).labelsHidden() } }
    if !session.isBroadcast { Menu("Playback Speed") { SpeedItems(session: session) } }
    Divider()
    if player.pictureSize != nil {
      Button("Save Picture", systemImage: "square.and.arrow.down") {
        Task { await session.savePicture() }
      }
      Button("Copy Picture", systemImage: "photo.on.rectangle") {
        Task { await session.copyPicture() }
      }
      SharePicture(session: session)
    }
    if player.pictureInPicture.isPossible || player.pictureInPicture.isActive {
      PictureInPictureButton(window: player.pictureInPicture)
    }
    Button(
      session.isFullScreen ? "Exit Full Screen" : "Enter Full Screen",
      systemImage: session.isFullScreen
        ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right"
    ) { session.window?.toggleFullScreen() }
    Toggle(
      "Float on Top", systemImage: "pin",
      isOn: Binding {
        session.floats
      } set: { _ in
        session.toggleFloating()
      })
    if session.url?.isFileURL == true {
      Divider()
      Button("Show in Finder", systemImage: "finder") { session.showInFinder() }
    }
  }
}
