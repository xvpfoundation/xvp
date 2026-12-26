import AVKit
import SwiftUI
import XVP

/// Keep transport and track selection available when the full-screen toolbar hides.
struct PlaybackBar: View {
  @Bindable var playback: DesktopPlayback
  private var player: XVPPlayer { playback.player }

  var body: some View {
    VStack(spacing: 0) {
      if let range = playback.seekRange {
        XVPPlaybackScrubber(
          player: player, range: range,
          onError: { playback.actionError = $0.localizedDescription })
      }
      HStack(spacing: 5) {
        Button(
          player.wantsPlayback ? "Pause" : "Play",
          systemImage: player.wantsPlayback ? "pause.fill" : "play.fill",
          action: playback.togglePlayback
        )
        .help("Play or pause (Space)").disabled(!playback.canPlay)
        Button("Back 10 seconds", systemImage: "gobackward.10") { playback.skip(-10) }
          .help("Back 10 seconds (←)").disabled(!playback.canSeek)
        Button("Forward 10 seconds", systemImage: "goforward.10") { playback.skip(10) }
          .help("Forward 10 seconds (→)").disabled(!playback.canSeek)
        Button("Next frame", systemImage: "forward.frame.fill", action: playback.step)
          .help("Next frame (.)").disabled(!playback.canStep)
        Text(time).monospacedDigit().lineLimit(1).fixedSize()
        if player.isLive && playback.canSeek {
          Button("Go live") {
            playback.perform {
              guard player.isLive, playback.canSeek else { return }
              try await player.goLive()
            }
          }.fixedSize().help("Jump to live playback")
        }
        Spacer(minLength: 0)
        if playback.hasOutput {
          Text(path).font(.caption).foregroundStyle(.secondary)
            .lineLimit(1).layoutPriority(-1).accessibilityLabel("Decoder, \(path)")
        }
        if let pip = player.pictureInPictureController,
          playback.trackMedia != nil || pip.isPictureInPictureActive
        {
          Button("Picture in Picture", systemImage: "pip") {
            if pip.isPictureInPictureActive {
              pip.stopPictureInPicture()
            } else if pip.isPictureInPicturePossible {
              pip.startPictureInPicture()
            } else {
              playback.actionError = "Picture in Picture is currently unavailable."
            }
          }.help("Picture in Picture")
        }
        Picker("Playback speed", selection: $playback.speed) {
          ForEach([Float(0.5), 0.75, 1, 1.25, 1.5, 2], id: \.self) { value in
            Text("\(value.formatted())×").tag(value)
          }
        }
        .frame(width: 72).labelsHidden().accessibilityLabel("Playback speed").help("Playback speed")
        Button(
          player.isMuted ? "Unmute" : "Mute",
          systemImage: player.isMuted ? "speaker.slash.fill" : "speaker.wave.2.fill"
        ) {
          player.isMuted.toggle()
        }
        .help(player.isMuted ? "Unmute (M)" : "Mute (M)")
        Slider(value: $playback.volume, in: 0...1)
          .frame(minWidth: 52, idealWidth: 90, maxWidth: 90)
          .accessibilityLabel("Volume").help("Volume (↑ / ↓)")
        TrackMenu(playback: playback)
          .menuIndicator(.hidden).fixedSize()
        Button("Toggle Full Screen", systemImage: "arrow.up.left.and.arrow.down.right") {
          NSApp.keyWindow?.toggleFullScreen(nil)
        }
        .help("Toggle Full Screen (⌃⌘F)")
      }
      .labelStyle(.iconOnly).buttonStyle(TransportStyle())
      .frame(height: 44)
    }
    .padding(.horizontal, 18)
    .background(Color(nsColor: .windowBackgroundColor))
  }

  private var time: String {
    func stamp(_ value: Double) -> String {
      guard value.isFinite, (0...1e12).contains(value) else { return "–:––" }
      let clock = Duration.seconds(value.rounded(.down))
      return value >= 3600
        ? clock.formatted(.time(pattern: .hourMinuteSecond))
        : clock.formatted(.time(pattern: .minuteSecond))
    }
    let position = player.requestedPosition ?? player.currentTime
    if player.isLive {
      guard let edge = playback.seekRange?.upperBound, edge - position >= 1 else { return "LIVE" }
      return "−" + stamp(edge - position) + " LIVE"
    }
    return stamp(position) + (player.duration.map { " / " + stamp($0) } ?? "")
  }

  private var path: String {
    guard player.usesSoftwareDecoding else { return "AVPlayer" }
    return player.progress.usesVideoToolbox ? "VideoToolbox" : "FFmpeg"
  }
}

private struct TransportStyle: ButtonStyle {
  @Environment(\.isEnabled) private var enabled
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .frame(minWidth: 26, minHeight: 28)
      .contentShape(.rect)
      .background(.primary.opacity(configuration.isPressed ? 0.12 : 0), in: .rect(cornerRadius: 6))
      .opacity(enabled ? 1 : 0.4)
  }
}

struct TrackMenu: View {
  let playback: DesktopPlayback
  private var player: XVPPlayer { playback.player }

  var body: some View {
    Menu("Playback options", systemImage: "slider.horizontal.3") {
      Menu("Video size") {
        Button("Fit") { player.videoSizing = .fit }
        Button("Fill") { player.videoSizing = .fill }
        Button("Stretch") { player.videoSizing = .stretch }
        Button("4∶3") { player.videoSizing = .fourByThree }
        Button("16∶9") { player.videoSizing = .sixteenByNine }
      }
      if let media = playback.trackMedia {
        if let dash = media.dash {
          Menu("Quality") {
            Button("Automatic") { selectDASH(0, player.options.audioLanguage) }
            ForEach(dash.levels, id: \.bitrate) { level in
              Button("\(level.label) · \(level.bitrate / 1000) kbps") {
                selectDASH(level.bitrate, player.options.audioLanguage)
              }
            }
          }
          Menu("Audio") {
            ForEach(dash.audioLanguages, id: \.self) { language in
              Button(language) { selectDASH(player.options.videoBitrate, language) }
            }
          }.disabled(dash.audioLanguages.isEmpty)
        } else {
          tracks(.audio, in: media)
          tracks(.subtitle, in: media)
        }
      }
    }
    .help("Playback options")
  }

  private func tracks(_ kind: XVPTrack.Kind, in media: XVPMedia) -> some View {
    let tracks = media.tracks.filter { $0.kind == kind }
    return Menu(kind == .audio ? "Audio" : "Subtitles") {
      if kind == .subtitle {
        Button(tracks.contains(where: \.selected) ? "Off" : "✓ Off") { select(kind, nil) }
      }
      ForEach(tracks) { track in
        let label = [track.language, track.title, track.codec].filter { !$0.isEmpty }.joined(
          separator: " · ")
        Button("\(track.selected ? "✓ " : "")\(Int(track.id) + 1)  \(label)") {
          select(kind, track.id)
        }
      }
    }.disabled(tracks.isEmpty)
  }

  private func select(_ kind: XVPTrack.Kind, _ id: Int32?) {
    playback.perform {
      guard playback.trackMedia != nil else { return }
      try await player.select(kind, id: id)
    }
  }

  private func selectDASH(_ bitrate: UInt64, _ language: String) {
    playback.perform {
      guard playback.trackMedia?.dash != nil else { return }
      try await player.selectDASH(videoBitrate: bitrate, audioLanguage: language)
    }
  }
}
