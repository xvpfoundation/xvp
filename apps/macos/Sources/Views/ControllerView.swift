import SwiftUI
import XVP

/// The playback buttons and timeline.
struct ControllerView: View {
  let session: Session
  let width: CGFloat

  /// Below the timeline.
  static let bottom: CGFloat = 12
  static let widest: CGFloat = 552
  private static let corner: CGFloat = 28

  var body: some View {
    let list = session.queue.items.count > 1
    VStack(spacing: 5) {
      ViewThatFits(in: .horizontal) {
        row(slider: true, tools: session.preferences.tools, list: list)
        row(slider: true, tools: [.captions, .pip], list: list)
        row(slider: false, tools: [.captions, .pip], list: list)
        row(slider: false, tools: [.pip], list: list)
        row(slider: false, tools: [.pip], list: false)
        row(slider: false, tools: [], list: false)
      }
      TimeRow(session: session).playbackCoordinates()
    }
    .padding(.horizontal, 18).padding(.top, 10).padding(.bottom, Self.bottom)
    .frame(width: max(width, 0))
    .contentShape(.rect(cornerRadius: Self.corner))
    .onPane(cornerRadius: Self.corner)
    .environment(\.colorScheme, .dark)
    .contextMenu {
      Menu(String(localized: .macControlOptions)) {
        ToolOptions(preferences: session.preferences)
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(String(localized: .macControls))
  }

  private func row(slider: Bool, tools: Set<PlaybackTool>, list: Bool) -> some View {
    TransportLayout {
      HStack(spacing: 6) {
        VolumeControl(session: session, isNarrow: !slider)
      }
      TransportButtons(session: session, isNarrow: !slider, showsList: list)
        .playbackCoordinates()
      HStack(spacing: 5) {
        ToolButtons(
          session: session, visible: tools.intersection(session.preferences.tools),
          showsList: !list && session.queue.items.count > 1)
      }
      // A button press can end its own animation while the controls are moving.
      .geometryGroup()
    }
  }
}

/// Reserve equal space for both sides, even when a tool disappears.
struct TransportLayout: SwiftUI.Layout {
  nonisolated static func requiredWidth(_ start: CGFloat, _ center: CGFloat, _ end: CGFloat)
    -> CGFloat
  {
    center + 2 * (max(start, end) + 8)
  }

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    let sizes = subviews.map { $0.sizeThatFits(.unspecified) }
    guard sizes.count == 3 else { return .zero }
    let ideal = Self.requiredWidth(sizes[0].width, sizes[1].width, sizes[2].width)
    let offered = proposal.width ?? ideal
    return CGSize(
      width: offered.isFinite ? max(ideal, offered) : ideal, height: sizes.map(\.height).max() ?? 0)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    for (view, fraction) in zip(subviews, [CGFloat.zero, 0.5, 1.0]) {
      let x = bounds.minX + fraction * (bounds.width - view.sizeThatFits(.unspecified).width)
      view.place(
        at: CGPoint(x: x, y: bounds.midY), anchor: UnitPoint(x: 0, y: 0.5), proposal: .unspecified)
    }
  }
}

enum PlaybackTool: String, Codable, CaseIterable {
  case captions, speed, pip, panel
  var title: String {
    switch self {
    case .captions: String(localized: .macAudioSubtitles)
    case .speed: String(localized: .macPlaybackSpeed)
    case .pip: String(localized: .macPictureInPicture)
    case .panel: String(localized: .macSidePanel)
    }
  }
}

struct ToolOptions: View {
  let preferences: Preferences
  var body: some View {
    ForEach(PlaybackTool.allCases, id: \.self) { tool in
      Toggle(
        tool.title,
        isOn: Binding {
          preferences.tools.contains(tool)
        } set: { visible in
          if visible { preferences.tools.insert(tool) } else { preferences.tools.remove(tool) }
        })
    }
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
        Button(String(localized: .macPrevious), systemImage: "backward.end.fill") {
          session.playPrevious()
        }
        .buttonStyle(ControlButtonStyle())
        .disabled(!session.queue.hasPrevious)
        .help(String(localized: .macPlayTheOneBeforeInThePlaylist))
      }
      if !session.isBroadcast {
        Button(String(localized: .macBackSeconds(skip)), systemImage: "gobackward.\(skip)") {
          session.skip(forward: false, quietly: true)
        }
        .buttonStyle(ControlButtonStyle(size: .large))
        .disabled(!session.canSeek)
        .help(String(localized: .macGoBackSeconds(skip)))
      }
      PlayButton(session: session)
      if !session.isBroadcast { ForwardButton(session: session).disabled(!session.canSeek) }
      if showsList {
        Button(String(localized: .macNext), systemImage: "forward.end.fill") { session.playNext() }
          .buttonStyle(ControlButtonStyle())
          .disabled(!session.queue.hasNext)
          .help(String(localized: .macPlayTheNextOneInThePlaylist))
      }
    }
  }
}

private struct PlayButton: View {
  let session: Session
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let isPlaying = session.isPlaying
    let ended = session.player.status == .ended
    let title =
      ended
      ? String(localized: .macStartOver)
      : isPlaying ? String(localized: .macPause) : String(localized: .macPlay)
    Button {
      session.togglePlayback()
    } label: {
      Label(
        title,
        systemImage: ended
          ? "arrow.counterclockwise.circle.fill"
          : isPlaying ? "pause.circle.fill" : "play.circle.fill"
      )
      .contentTransition(
        reduceMotion ? .identity : .symbolEffect(.replace.downUp, options: .speed(2)))
    }
    .buttonStyle(ControlButtonStyle(size: .extraLarge))
    .help(title)
    // Whoever speaks to the Mac says what they want, and not what the button is called now.
    .accessibilityInputLabels(
      ended
        ? [title, String(localized: .macPlay)]
        : [String(localized: .macPlay), String(localized: .macPause)])
  }
}

private struct VolumeControl: View {
  let session: Session
  let isNarrow: Bool
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let player = session.player
    Button(
      session.isSilent ? String(localized: .macTurnSoundOn) : String(localized: .macMute),
      systemImage: session.volumeSymbol
    ) {
      session.toggleMute(quietly: true)
    }
    .buttonStyle(ControlButtonStyle())
    .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
    .help(
      session.isSilent
        ? String(localized: .macTurnTheSoundOn) : String(localized: .macTurnTheSoundOff))
    if !isNarrow {
      Slider(
        value: Binding {
          player.isMuted ? 0 : Double(player.volume)
        } set: {
          session.setVolume($0, quietly: true)
        }
      ) {
        Text(String(localized: .macVolumeAction))
      }
      .labelsHidden()
      .controlSize(.mini)
      .tint(.white)
      .frame(width: 72)
    }
  }
}

private struct ToolButtons: View {
  let session: Session
  let visible: Set<PlaybackTool>
  /// Whether the menu has what the buttons in the middle leave out.
  let showsList: Bool

  var body: some View {
    let active = session.player.pictureInPicture.isActive
    let hasSpeed = !session.isBroadcast
    let title: String =
      session.panel == nil
      ? String(localized: .macShowSidePanel) : String(localized: .macHideSidePanel)
    if visible.contains(.captions) {
      ControlMenu(title: PlaybackTool.captions.title, symbol: "captions.bubble") {
        LanguageItems(session: session)
      }.help(String(localized: .macChooseSubtitlesAndSound))
    }
    if visible.contains(.speed), hasSpeed {
      ControlMenu(title: PlaybackTool.speed.title, symbol: "gauge.with.dots.needle.67percent") {
        SpeedItems(session: session)
      }.help(String(localized: .macChooseHowFastItPlays))
    }
    if visible.contains(.pip) || active {
      PictureInPictureButton(session: session).buttonStyle(ControlButtonStyle())
    }
    if visible.contains(.panel) {
      Button(title, systemImage: "sidebar.trailing", action: togglePanel)
        .buttonStyle(ControlButtonStyle(isOn: session.panel != nil)).help(title)
    }
    if showsList || !visible.contains(.captions) || (!visible.contains(.speed) && hasSpeed)
      || (!visible.contains(.pip) && !active) || !visible.contains(.panel)
    {
      ControlMenu(title: String(localized: .macMore), symbol: "ellipsis.circle") {
        if showsList {
          Button(String(localized: .macPlayNext)) { session.playNext() }.disabled(
            !session.queue.hasNext)
          Button(String(localized: .macPlayPrevious)) { session.playPrevious() }.disabled(
            !session.queue.hasPrevious)
          Divider()
        }
        if !visible.contains(.captions) { LanguageItems(session: session) }
        if !visible.contains(.speed), hasSpeed {
          Menu(PlaybackTool.speed.title) { SpeedItems(session: session) }
        }
        if !visible.contains(.pip), !active { PictureInPictureButton(session: session) }
        if !visible.contains(.panel) {
          Button(title, systemImage: "sidebar.trailing", action: togglePanel)
        }
        Divider()
        Menu(String(localized: .macControlOptions)) {
          ToolOptions(preferences: session.preferences)
        }
      }.help(String(localized: .macMore))
    }
  }

  private func togglePanel() {
    session.panel = session.panel == nil ? session.firstPanel : nil
  }
}

/// A menu that looks like the buttons next to it.
private struct ControlMenu<Items: View>: View {
  let title: String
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
    Button {
      session.asksForTime = true
    } label: {
      Text(Timecode.text(time, in: player.duration))
    }.buttonStyle(.plain).disabled(!session.canSeek).help(String(localized: .macGoToTime))
      .frame(minWidth: 34, alignment: .trailing)
      .fixedSize()
      .accessibilityLabel(String(localized: .macPosition))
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
    let label =
      showsRemaining
      ? Timecode.remaining(left, duration: duration) : Timecode.text(duration, in: duration)
    Button {
      session.preferences.showsRemaining.toggle()
    } label: {
      // Keep the minus sign with the time when the surrounding text reads right to left.
      Text(verbatim: "\u{2066}\(label)\u{2069}")
        .frame(minWidth: 38, alignment: .leading)
        .fixedSize()
        .contentShape(.rect)
    }
    .buttonStyle(.plain)
    .help(
      showsRemaining
        ? String(localized: .macShowHowLongTheFilmIs) : String(localized: .macShowHowMuchIsLeft)
    )
    .accessibilityLabel(
      showsRemaining ? String(localized: .macTimeLeft) : String(localized: .macLength)
    )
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
    .help(
      isAtEdge
        ? String(localized: .macThisIsWhatHappensNow) : String(localized: .macGoToWhatHappensNow)
    )
    .accessibilityValue(
      isAtEdge ? String(localized: .macPlayingLive) : String(localized: .macBehind)
    )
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
      Text(String(localized: .macLive))
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(String(localized: .macLive))
  }
}
