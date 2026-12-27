import SwiftUI
import XVP

/// The buttons and the timeline on one pane of glass.
struct ControllerView: View {
  let session: Session
  let width: CGFloat

  /// Below the timeline.
  static let bottom: CGFloat = 9
  /// In a large window.
  static let widest: CGFloat = 480
  /// Below this, the volume has no slider and the tools share one menu.
  private static let narrow: CGFloat = 460
  /// Below this, the menu also takes the buttons of the playlist.
  private static let narrowest: CGFloat = 340
  private static let corner: CGFloat = 22

  var body: some View {
    let isNarrow = width < Self.narrow
    let fitsList = width >= Self.narrowest
    let hasList = session.queue.items.count > 1
    VStack(spacing: 6) {
      ZStack {
        TransportButtons(
          session: session, isNarrow: isNarrow, showsList: hasList && fitsList)
        HStack(spacing: 2) {
          VolumeControl(session: session, isNarrow: isNarrow)
          Spacer(minLength: 0)
          ToolButtons(
            session: session, isNarrow: isNarrow, showsList: hasList && !fitsList)
        }
      }
      TimeRow(session: session)
    }
    .padding(.horizontal, 14).padding(.top, 8).padding(.bottom, Self.bottom)
    .frame(width: max(width, 0))
    .contentShape(.rect(cornerRadius: Self.corner))
    .onGlass(cornerRadius: Self.corner)
    .accessibilityElement(children: .contain)
    .accessibilityLabel("Controls")
  }
}

private struct TransportButtons: View {
  let session: Session
  let isNarrow: Bool
  /// Whether there is room for the buttons of the playlist.
  let showsList: Bool

  var body: some View {
    let skip = session.preferences.skip
    HStack(spacing: isNarrow ? 4 : 8) {
      if showsList {
        Button("Previous", systemImage: "backward.end.fill") { session.playPrevious() }
          .buttonStyle(ControlButtonStyle())
          .disabled(!session.queue.hasPrevious)
          .help("Play the one before in the playlist")
      }
      if !session.isBroadcast {
        Button("Back \(skip) seconds", systemImage: "gobackward.\(skip)") {
          session.skip(forward: false, quietly: true)
        }
        .buttonStyle(ControlButtonStyle(size: .large))
        .disabled(!session.canSeek)
        .help("Go back \(skip) seconds")
      }
      PlayButton(session: session)
      if !session.isBroadcast { ForwardButton(session: session).disabled(!session.canSeek) }
      if showsList {
        Button("Next", systemImage: "forward.end.fill") { session.playNext() }
          .buttonStyle(ControlButtonStyle())
          .disabled(!session.queue.hasNext)
          .help("Play the next one in the playlist")
      }
    }
  }
}

private struct PlayButton: View {
  let session: Session

  var body: some View {
    let isPlaying = session.isPlaying
    Button {
      session.togglePlayback()
    } label: {
      Label(
        isPlaying ? "Pause" : "Play",
        systemImage: session.player.status == .ended
          ? "arrow.counterclockwise" : isPlaying ? "pause.fill" : "play.fill"
      )
      .contentTransition(.symbolEffect(.replace.downUp, options: .speed(2)))
    }
    .buttonStyle(ControlButtonStyle(size: .extraLarge))
    .help(isPlaying ? "Pause" : "Play")
    // Whoever speaks to the Mac says what they want, and not what the button is called now.
    .accessibilityInputLabels(["Play", "Pause"])
  }
}

private struct VolumeControl: View {
  let session: Session
  let isNarrow: Bool

  var body: some View {
    let player = session.player
    Button(session.isSilent ? "Turn sound on" : "Mute", systemImage: session.volumeSymbol) {
      session.toggleMute(quietly: true)
    }
    .buttonStyle(ControlButtonStyle())
    .contentTransition(.symbolEffect(.replace))
    .help(session.isSilent ? "Turn the sound on" : "Turn the sound off")
    if !isNarrow {
      Slider(
        value: Binding {
          player.isMuted ? 0 : Double(player.volume)
        } set: {
          session.setVolume($0, quietly: true)
        }
      ) {
        Text("Volume")
      }
      .labelsHidden()
      .controlSize(.mini)
      // The film has no color of its own here. On glass, `.primary` is a dull gray.
      .tint(.white)
      .frame(width: 72)
    }
  }
}

private struct ToolButtons: View {
  let session: Session
  let isNarrow: Bool
  /// Whether the menu has what the buttons in the middle leave out.
  let showsList: Bool

  var body: some View {
    if isNarrow {
      ControlMenu(title: "More", symbol: "ellipsis") {
        if showsList {
          Button("Play Next") { session.playNext() }.disabled(!session.queue.hasNext)
          Button("Play Previous") { session.playPrevious() }
            .disabled(!session.queue.hasPrevious)
          Divider()
        }
        LanguageItems(session: session)
        Divider()
        if !session.isBroadcast {
          Menu("Playback Speed") { SpeedItems(session: session) }
        }
        PictureInPictureButton(window: session.player.pictureInPicture).labelStyle(.titleOnly)
      }
    } else {
      ControlMenu(title: "Subtitles and sound", symbol: "captions.bubble") {
        LanguageItems(session: session)
      }
      .help("Choose subtitles and sound")
      if !session.isBroadcast {
        ControlMenu(title: "Speed", symbol: "gauge.with.dots.needle.67percent") {
          SpeedItems(session: session)
        }
        .help("Choose how fast it plays")
      }
      PictureInPictureButton(window: session.player.pictureInPicture)
        .buttonStyle(ControlButtonStyle())
    }
    let title: LocalizedStringKey = session.panel == nil ? "Show Side Panel" : "Hide Side Panel"
    Button(title, systemImage: "sidebar.right") {
      session.panel = session.panel == nil ? session.firstPanel : nil
    }
    .buttonStyle(ControlButtonStyle(isOn: session.panel != nil))
    .help(title)
  }
}

/// A menu that looks like the buttons next to it.
private struct ControlMenu<Items: View>: View {
  let title: LocalizedStringKey
  let symbol: String
  @ViewBuilder let items: Items

  var body: some View {
    Menu {
      items
    } label: {
      // Inside, so that the whole circle opens the menu and not only its symbol.
      ControlFace { Label(title, systemImage: symbol) }
    }
    .menuStyle(.button)
    .buttonStyle(.plain)
    .menuIndicator(.hidden)
    .fixedSize()
  }
}

/// The position, the timeline and what is left. A broadcast only says that it is live.
private struct TimeRow: View {
  let session: Session

  var body: some View {
    let player = session.player
    HStack(spacing: 8) {
      if !session.isBroadcast {
        ElapsedTime(session: session)
        TimelineBar(session: session)
      }
      if !player.isLive {
        RemainingTime(session: session)
      } else if player.timeline == nil {
        LiveLabel(symbol: "circle.fill", isAtEdge: true)
      } else {
        // Whoever stopped a broadcast for a moment is behind it, and needs the way back.
        LiveButton(player: player)
      }
    }
    .frame(height: TimelineBar.height)
    .opacity(isKnown ? 1 : 0)
    .font(.subheadline.weight(.medium).monospacedDigit())
  }

  /// Whether the source said by now if it has a timeline.
  private var isKnown: Bool {
    if session.player.isLive { return session.keepsPast != nil }
    return session.player.timeline != nil || session.isFile
  }
}

private struct ElapsedTime: View {
  let session: Session
  @State private var second: TimeInterval?

  var body: some View {
    let player = session.player
    let time = session.scrubbing.time ?? second ?? player.clock.time
    Text(Timecode.text(time, in: player.duration))
      .frame(minWidth: 34, alignment: .trailing)
      .fixedSize()
      .accessibilityLabel("Position")
      .accessibilityValue(Timecode.spoken(time))
      .background { ClockWatch(clock: player.clock, step: 1, time: $second) }
  }
}

/// A click changes between what is left and how long the film is.
private struct RemainingTime: View {
  let session: Session
  @State private var second: TimeInterval?

  var body: some View {
    let player = session.player
    let showsRemaining = session.preferences.showsRemaining
    let time = session.scrubbing.time ?? second ?? player.clock.time
    let duration = player.duration ?? 0
    // Both labels have the same whole second, so that they never add up to something else.
    let left = max(duration.rounded(.down) - time.rounded(.down), 0)
    Button {
      session.preferences.showsRemaining.toggle()
    } label: {
      Text(
        showsRemaining
          ? "−" + Timecode.text(left, in: duration) : Timecode.text(duration, in: duration)
      )
      .frame(minWidth: 38, alignment: .leading)
      .fixedSize()
      .contentShape(.rect)
    }
    .buttonStyle(.plain)
    .help(showsRemaining ? "Show how long the film is" : "Show how much is left")
    .accessibilityLabel(showsRemaining ? "Time left" : "Length")
    .accessibilityValue(Timecode.spoken(showsRemaining ? left : duration))
    .background { ClockWatch(clock: player.clock, step: 1, time: $second) }
  }
}

extension MediaTimeline {
  /// Whether a viewer of a live stream sees what happens now.
  func isAtEdge(_ time: TimeInterval) -> Bool { liveEdge - time < liveDistance + 5 }
}

private struct LiveButton: View {
  let player: Player
  @State private var second: TimeInterval?

  var body: some View {
    let isAtEdge = player.timeline?.isAtEdge(second ?? player.clock.time) ?? true
    Button {
      if !isAtEdge { player.seekToLive() }
    } label: {
      LiveLabel(symbol: isAtEdge ? "circle.fill" : "forward.end.fill", isAtEdge: isAtEdge)
        .contentShape(.rect)
    }
    .buttonStyle(.plain)
    .help(isAtEdge ? "This is what happens now" : "Go to what happens now")
    .accessibilityValue(isAtEdge ? "Playing live" : "Behind")
    .background { ClockWatch(clock: player.clock, step: 1, time: $second) }
  }
}

private struct LiveLabel: View {
  let symbol: String
  let isAtEdge: Bool

  var body: some View {
    HStack(spacing: 4) {
      Image(systemName: symbol).imageScale(.small)
        .foregroundStyle(isAtEdge ? AnyShapeStyle(.red) : AnyShapeStyle(.primary))
      Text("LIVE")
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("Live")
  }
}
