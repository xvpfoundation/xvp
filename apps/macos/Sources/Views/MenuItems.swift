import SwiftUI
import XVP

/// Subtitles and languages, for the menu bar and the controls.
struct LanguageItems: View {
  let session: Session

  var body: some View {
    SubtitleItems(session: session)
    if session.player.audioTracks.count > 1 { SoundItems(player: session.player) }
    Divider()
    Button(String(localized: .macSubtitleSettings), systemImage: "captions.bubble") {
      session.panel = .subtitles
    }
    Button(String(localized: .macAudioOutput), systemImage: "speaker.wave.2") {
      session.panel = .audio
    }
  }
}

struct SubtitleItems: View {
  let session: Session

  var body: some View {
    let player = session.player
    Picker(
      String(localized: .macSubtitles),
      selection: Binding {
        player.selectedSubtitleTrack?.id
      } set: { id in
        session.choose(subtitles: player.subtitleTracks.first { $0.id == id }, quietly: true)
      }
    ) {
      Text(String(localized: .macOff)).tag(MediaTrack.ID?.none)
      ForEach(player.subtitleTracks) {
        Text($0.title(in: player.subtitleTracks)).tag(Optional($0.id))
      }
    }
    .pickerStyle(.inline)
    if player.selectedSubtitleTrack != nil, !player.availableSecondarySubtitles.isEmpty {
      SecondarySubtitlePicker(player: player).pickerStyle(.menu)
    }
    Button(String(localized: .macAddSubtitles), systemImage: "plus.bubble") {
      Task { await session.pickSubtitles() }
    }
    Button(String(localized: .macCaptionLink), systemImage: "link") {
      session.asksForCaptionURL = true
    }
    .disabled(session.downloadingCaptions)
  }
}

struct SecondarySubtitlePicker: View {
  let player: Player

  var body: some View {
    Picker(
      String(localized: .macSecondarySubtitles),
      selection: Binding {
        player.secondarySubtitleTrack?.id
      } set: { id in
        player.secondarySubtitleTrack = player.availableSecondarySubtitles.first {
          $0.id == id
        }
      }
    ) {
      Text(.macOff).tag(Optional<MediaTrack.ID>.none)
      ForEach(player.availableSecondarySubtitles) { track in
        Text(track.title(in: player.subtitleTracks)).tag(Optional(track.id))
      }
    }
  }
}

struct SoundItems: View {
  let player: Player

  var body: some View {
    Picker(
      String(localized: .macSound),
      selection: Binding {
        player.selectedAudioTrack?.id
      } set: { id in
        player.selectedAudioTrack = player.audioTracks.first { $0.id == id }
      }
    ) {
      ForEach(player.audioTracks) { Text($0.title(in: player.audioTracks)).tag(Optional($0.id)) }
    }
    .pickerStyle(.inline)
  }
}

struct SpeedItems: View {
  let session: Session

  var body: some View {
    Picker(
      String(localized: .macPlaybackSpeed),
      selection: Binding {
        session.player.rate
      } set: {
        session.setSpeed($0, quietly: true)
      }
    ) {
      ForEach(Session.speeds, id: \.self) {
        Text(Session.name(ofSpeed: $0)).tag($0)
      }
      if !Session.speeds.contains(session.player.rate) {
        Text(Session.name(ofSpeed: session.player.rate)).tag(session.player.rate)
      }
    }
    .pickerStyle(.inline).labelsHidden()
    Button(String(localized: .macCustomSpeed), systemImage: "slider.horizontal.3") {
      session.panel = .video
    }
    Button(String(localized: .macNormalSpeed), systemImage: "arrow.counterclockwise") {
      session.setSpeed(1)
    }.disabled(
      session.player.rate == 1)
  }
}

/// Starts or ends Picture in Picture. A small window that is there can always be ended, also
/// while the next film has no picture yet.
struct PictureInPictureButton: View {
  let session: Session?

  var body: some View {
    let pip = session?.player.pictureInPicture
    let isActive = pip?.isActive == true
    Button(
      isActive ? String(localized: .macReturnToWindow) : String(localized: .macPictureInPicture),
      systemImage: isActive ? "pip.exit" : "pip.enter"
    ) { pip?.toggle() }
    .disabled(!isActive && pip?.isPossible != true)
    .help(
      KeyBindings.menuHelp(
        isActive ? .macBringThePictureBackIntoThisWindow : .macShowThePictureInASmallWindow,
        "⌃⌘P"))
  }
}

struct ShowInFinderButton: View {
  let action: () -> Void

  private var symbol: String {
    if #available(macOS 26, *) { return "finder" }
    return "folder"
  }

  var body: some View {
    Button(String(localized: .macShowInFinder), systemImage: symbol, action: action)
  }
}

struct SharePicture: View {
  let session: Session

  var body: some View {
    ShareLink(
      String(localized: .macSharePicture),
      item: SharedPicture { try await session.pictureToShare() },
      preview: SharePreview(String(localized: .macPictureOf(session.title))))
  }
}

/// What a click with the right button on the picture shows. It is short, and has only what
/// makes sense now.
struct ContextMenu: View {
  let session: Session

  var body: some View {
    let player = session.player
    Button(
      session.isPlaying ? String(localized: .macPause) : String(localized: .macPlay),
      systemImage: session.isPlaying ? "pause" : "play"
    ) { session.togglePlayback() }
    if session.queue.hasNext {
      Button(String(localized: .macPlayNext), systemImage: "forward.end") { session.playNext() }
    }
    Divider()
    Menu(String(localized: .macSubtitles), systemImage: "captions.bubble") {
      SubtitleItems(session: session).labelsHidden()
    }
    if session.subtitleText != nil {
      Button(String(localized: .macTranslateSubtitle), systemImage: "translate") {
        session.translateSubtitles()
      }
    }
    if player.audioTracks.count > 1 {
      Menu(String(localized: .macSound), systemImage: "speaker.wave.2") {
        SoundItems(player: player).labelsHidden()
      }
    }
    if !session.isBroadcast {
      Menu(String(localized: .macPlaybackSpeed), systemImage: "gauge.with.dots.needle.67percent") {
        SpeedItems(session: session)
      }
    }
    Divider()
    if player.pictureSize != nil {
      Button(String(localized: .macSavePicture), systemImage: "square.and.arrow.down") {
        Task { await session.savePicture() }
      }
      Button(String(localized: .macCopyPicture), systemImage: "photo.on.rectangle") {
        Task { await session.copyPicture() }
      }
      SharePicture(session: session)
    }
    if player.pictureSize != nil || session.player.pictureInPicture.isActive {
      PictureInPictureButton(session: session)
    }
    Button(
      session.isFullScreen
        ? String(localized: .macExitFullScreen) : String(localized: .macEnterFullScreen),
      systemImage: session.isFullScreen
        ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right"
    ) { session.window?.toggleFullScreen() }
    Toggle(
      String(localized: .macFloatOnTop), systemImage: "pin",
      isOn: Binding {
        session.floats
      } set: { _ in
        session.toggleFloating()
      })
    if session.url?.isFileURL == true {
      Divider()
      ShowInFinderButton { session.showInFinder() }
    }
  }
}
