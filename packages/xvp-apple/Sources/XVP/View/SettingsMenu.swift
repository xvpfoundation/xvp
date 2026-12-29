import SwiftUI

/// Subtitles, sound, quality and speed.
struct SettingsMenu: View {
  let player: Player
  @Environment(ControlsPresence.self) private var presence: ControlsPresence?
  @Environment(\.locale) private var locale

  var body: some View {
    let labels = MenuLabels(locale)
    Menu {
      MenuContent(player: player, labels: labels)
        // Not every system says when a menu closes, so this has an end.
        .onAppear { presence?.show(for: .seconds(30)) }
        .onDisappear { presence?.show() }
    } label: {
      Label(labels.settings, systemImage: "ellipsis.circle")
    }
    #if os(macOS)
      .menuStyle(.button)
      .menuIndicator(.hidden)
    #endif
  }
}

private struct MenuContent: View {
  @Bindable var player: Player
  let labels: MenuLabels

  var body: some View {
    TrackPicker(
      title: labels.subtitles, symbol: "captions.bubble", none: labels.off,
      tracks: player.subtitleTracks, selection: $player.selectedSubtitleTrack)
    if player.selectedSubtitleTrack != nil {
      TrackPicker(
        title: labels.secondLanguage, symbol: "captions.bubble", none: labels.off,
        tracks: player.availableSecondarySubtitles, selection: $player.secondarySubtitleTrack)
    }
    if player.audioTracks.count > 1 {
      TrackPicker(
        title: labels.audio, symbol: "waveform", none: nil, tracks: player.audioTracks,
        selection: $player.selectedAudioTrack)
    }
    if player.videoTracks.count > 1 {
      TrackPicker(
        title: labels.quality, symbol: "sparkles.tv", none: labels.automatic,
        tracks: player.videoTracks.reversed(), selection: $player.selectedVideoTrack)
    }
    if !player.info.chapters.isEmpty {
      ChapterMenu(title: labels.chapters, chapters: player.info.chapters) { player.seek(to: $0) }
    }
    Picker(selection: $player.rate) {
      ForEach([0.25, 0.5, 0.75, 1, 1.25, 1.5, 2, 2.5, 3], id: \.self) { rate in
        Text(verbatim: rate.formatted(.number.precision(.fractionLength(0...2))) + "×").tag(rate)
      }
    } label: {
      Label(labels.speed, systemImage: "gauge.with.dots.needle.67percent")
    }
    .pickerStyle(.menu)
  }
}

private struct ChapterMenu: View {
  let title: String
  let chapters: [XVPChapter]
  let seek: (TimeInterval) -> Void
  @Environment(\.locale) private var locale

  var body: some View {
    Menu {
      // Two chapters can have the same name and even the same start.
      ForEach(Array(chapters.enumerated()), id: \.offset) { _, chapter in
        let time = Stamp.text(chapter.start, locale: locale)
        Button {
          seek(chapter.start)
        } label: {
          Text(verbatim: chapter.title.isEmpty ? time : chapter.title)
          if !chapter.title.isEmpty { Text(verbatim: time) }
        }
      }
    } label: {
      Label(title, systemImage: "list.bullet")
    }
  }
}

private struct TrackPicker: View {
  let title: String
  let symbol: String
  /// What no choice is called, if there can be none.
  let none: String?
  let tracks: [MediaTrack]
  @Binding var selection: MediaTrack?

  var body: some View {
    if !tracks.isEmpty {
      Picker(selection: $selection) {
        if let none { Text(verbatim: none).tag(MediaTrack?.none) }
        ForEach(tracks) { track in Text(verbatim: track.name).tag(Optional(track)) }
      } label: {
        Label(title, systemImage: symbol)
      }
      .pickerStyle(.menu)
    }
  }
}
