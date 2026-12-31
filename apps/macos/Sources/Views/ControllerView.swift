import SwiftUI
import XVP

/// The playback buttons and timeline.
struct ControllerView: View {
  let session: Session
  let width: CGFloat
  @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver
  @AccessibilityFocusState private var controlsFocused: Bool

  /// Below the timeline.
  static let bottom: CGFloat = 12
  static let widest: CGFloat = 552
  private static let corner: CGFloat = 28

  var body: some View {
    let list = session.queue.items.count > 1
    let captions = session.player.selectedSubtitleTrack != nil
    let compact = PlaybackTool.compact(captions: captions, speed: session.player.rate)
    let priority: Set<PlaybackTool> =
      captions ? [.captions] : (session.player.rate != 1 ? [.speed] : [.pip])
    VStack(spacing: 5) {
      ViewThatFits(in: .horizontal) {
        row(slider: true, tools: session.preferences.tools, list: list)
        row(slider: false, tools: session.preferences.tools, list: list)
        row(slider: true, tools: compact, list: list)
        row(slider: false, tools: compact, list: list)
        row(slider: false, tools: priority, list: list)
        row(slider: false, tools: priority, list: false)
        row(slider: false, tools: [], list: false)
      }
      TimeRow(session: session, width: width)
    }
    .padding(.horizontal, 18).padding(.top, 10).padding(.bottom, Self.bottom)
    .frame(width: max(width, 0))
    .contentShape(.rect(cornerRadius: Self.corner))
    .onPane(cornerRadius: Self.corner)
    .environment(\.colorScheme, .dark)
    .contextMenu {
      Button(String(localized: .macResetControls), systemImage: "arrow.counterclockwise") {
        session.preferences.controllerPlace = Preferences.controllerHome
      }
      .disabled(session.preferences.controllerPlace == Preferences.controllerHome)
      Divider()
      Menu(String(localized: .macControlOptions), systemImage: "slider.horizontal.3") {
        ToolOptions(preferences: session.preferences)
      }
    }
    .accessibilityElement(children: .contain)
    .accessibilityLabel(String(localized: .macControls))
    .accessibilityFocused($controlsFocused)
    .onChange(of: session.panel) { old, panel in
      if voiceOver && old != nil && panel == nil { controlsFocused = true }
    }
  }

  private func row(slider: Bool, tools: Set<PlaybackTool>, list: Bool) -> some View {
    TransportLayout {
      HStack(spacing: 6) {
        VolumeControl(session: session, isNarrow: !slider)
      }
      TransportButtons(session: session, spacing: slider ? 8 : 4, showsList: list)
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

  static func compact(captions: Bool, speed: Double) -> Set<Self> {
    guard speed != 1 else { return [.captions, .pip] }
    return captions ? [.captions, .speed] : [.speed, .pip]
  }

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

struct TransportButtons: View {
  let session: Session
  let spacing: CGFloat
  /// Whether there is room for the buttons of the playlist.
  let showsList: Bool
  var showsSkips = true
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let skip = session.preferences.skip
    let canSkip = showsSkips && !session.isBroadcast
    HStack(spacing: spacing) {
      if showsList { TrackButton(session: session, forward: false) }
      if canSkip {
        Button(String(localized: .macBackSeconds(skip)), systemImage: "gobackward.\(skip)") {
          session.skip(forward: false, quietly: true)
        }
        .buttonStyle(ControlButtonStyle(size: .large))
        .symbolEffectsRemoved(reduceMotion)
        .symbolEffect(
          .rotate.counterClockwise.byLayer, options: .speed(2.5), value: session.backwardSkips
        )
        .disabled(!session.canSeek)
        .help(session.preferences.keys.help(String(localized: .macGoBackSeconds(skip)), .backward))
      }
      PlayButton(session: session)
      if canSkip {
        ForwardButton(session: session)
          .symbolEffectsRemoved(reduceMotion)
          .symbolEffect(
            .rotate.clockwise.byLayer, options: .speed(2.5), value: session.forwardSkips
          )
          .disabled(!session.canSeek)
      }
      if showsList { TrackButton(session: session, forward: true) }
    }
    .playbackCoordinates()
  }
}

private struct TrackButton: View {
  let session: Session
  let forward: Bool

  var body: some View {
    Button(
      String(localized: forward ? .macNext : .macPrevious),
      systemImage: forward ? "forward.end.fill" : "backward.end.fill"
    ) {
      if forward { session.playNext() } else { session.playPrevious() }
    }
    .buttonStyle(ControlButtonStyle())
    .disabled(forward ? !session.queue.hasNext : !session.queue.hasPrevious)
    .help(
      forward
        ? KeyBindings.menuHelp(.macPlayTheNextOneInThePlaylist, "⌘→")
        : KeyBindings.menuHelp(.macPlayTheOneBeforeInThePlaylist, "⌘←"))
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
        systemImage: ended ? "arrow.counterclockwise" : isPlaying ? "pause.fill" : "play.fill"
      )
      .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
      .foregroundStyle(.black)
      .frame(width: 36, height: 36)
      .background(.primary, in: .circle)
    }
    .buttonStyle(ControlButtonStyle(size: .extraLarge))
    .help(session.preferences.keys.help(title, .play))
    // Whoever speaks to the Mac says what they want, and not what the button is called now.
    .accessibilityInputLabels(
      ended
        ? [title, String(localized: .macPlay)]
        : [String(localized: .macPlay), String(localized: .macPause)])
  }
}

struct MuteButton: View {
  let session: Session
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    let silent = session.isSilent
    Button {
      session.toggleMute(quietly: true)
    } label: {
      Label {
        Text(String(localized: silent ? .macTurnSoundOn : .macMute))
      } icon: {
        Image(
          systemName: session.volumeSymbol,
          variableValue: silent ? nil : Double(session.player.volume)
        )
        .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
        .transaction(value: session.player.volume) { $0.disablesAnimations = true }
        .transaction { if reduceMotion { $0.disablesAnimations = true } }
      }
    }
    .help(
      session.preferences.keys.help(
        String(localized: silent ? .macTurnTheSoundOn : .macTurnTheSoundOff), .mute))
  }
}

private struct VolumeControl: View {
  let session: Session
  let isNarrow: Bool

  var body: some View {
    let player = session.player
    MuteButton(session: session).buttonStyle(ControlButtonStyle())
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
      .accessibilityValue(
        (player.isMuted ? 0 : Double(player.volume)).formatted(
          .percent.precision(.fractionLength(0)))
      )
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
    let captions = session.player.selectedSubtitleTrack != nil
    let rate = session.player.rate
    let speed = Session.name(ofSpeed: rate)
    if visible.contains(.captions) {
      ControlMenu(
        title: PlaybackTool.captions.title,
        symbol: captions ? "captions.bubble.fill" : "captions.bubble", isOn: captions
      ) {
        LanguageItems(session: session)
      }
      .accessibilityValue(
        captions ? String(localized: .macSubtitlesOn) : String(localized: .macSubtitlesOff)
      )
      .help(
        session.preferences.keys.help(String(localized: .macChooseSubtitlesAndSound), .captions))
    }
    if visible.contains(.speed), hasSpeed {
      ControlMenu(
        title: PlaybackTool.speed.title, symbol: "gauge.with.dots.needle.67percent",
        value: rate == 1 ? nil : speed
      ) {
        SpeedItems(session: session)
      }.accessibilityValue(speed).help(String(localized: .macChooseHowFastItPlays))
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
          Button(String(localized: .macPlayNext), systemImage: "forward.end") { session.playNext() }
            .disabled(
              !session.queue.hasNext)
          Button(String(localized: .macPlayPrevious), systemImage: "backward.end") {
            session.playPrevious()
          }.disabled(
            !session.queue.hasPrevious)
          Divider()
        }
        if !visible.contains(.captions) { LanguageItems(session: session) }
        if !visible.contains(.speed), hasSpeed {
          Menu(PlaybackTool.speed.title, systemImage: "gauge.with.dots.needle.67percent") {
            SpeedItems(session: session)
          }
        }
        if !visible.contains(.pip), !active { PictureInPictureButton(session: session) }
        if !visible.contains(.panel) {
          Button(title, systemImage: "sidebar.trailing", action: togglePanel)
        }
        Divider()
        Menu(String(localized: .macControlOptions), systemImage: "slider.horizontal.3") {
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
  var isOn = false
  var value: String?
  @ViewBuilder let items: Items

  var body: some View {
    Menu {
      items
    } label: {
      // Inside, so that the whole circle opens the menu and not only its symbol.
      ControlFace(isOn: isOn) {
        if let value {
          Text(value).font(.caption.bold().monospacedDigit()).lineLimit(1)
            .minimumScaleFactor(0.75).frame(width: ButtonSize.regular.rawValue)
        } else {
          Label(title, systemImage: symbol)
        }
      }.accessibilityLabel(title)
    }
    .menuStyle(.button)
    .buttonStyle(.plain)
    .menuIndicator(.hidden)
    .fixedSize()
  }
}

/// The position, the timeline and what is left. A broadcast only says that it is live.
struct TimeRow: View {
  let session: Session
  let width: CGFloat

  var body: some View {
    let player = session.player
    HStack(spacing: 8) {
      if session.sleep != nil {
        TimelineView(.periodic(from: .now, by: 1)) { _ in
          let remaining = session.secondsUntilSleep ?? 0
          Menu {
            SleepItems(session: session)
          } label: {
            HStack(spacing: 4) {
              Image(systemName: "moon.fill").foregroundStyle(.tint)
              if width >= 420 { Text(Timecode.text(remaining)) }
            }
          }
          .menuIndicator(.hidden).menuStyle(.borderlessButton).fixedSize()
          .accessibilityLabel(String(localized: .macSleepTimer))
          .accessibilityValue(Timecode.spoken(remaining))
          .help(String(localized: .macTimerRemaining(Timecode.spoken(remaining))))
        }
      }
      if session.isPrivate && !session.isMiniPlayer {
        let privacy = PrivateWindowLabel(title: .macPrivatePlayback)
          .font(.caption).foregroundStyle(.secondary).fixedSize()
        if width >= 420 { privacy } else { privacy.labelStyle(.iconOnly) }
      }
      if !session.isBroadcast {
        ElapsedTime(session: session, frames: frames)
        TimelineBar(session: session)
      }
      if !player.isLive {
        if let frames, session.showsFrames {
          Text(.macFrameNumber(frames.count.formatted(.number.grouping(.never))))
            .fixedSize()
            .accessibilityLabel(String(localized: .macTotalFrames))
            .accessibilityValue(frames.count.formatted())
        } else {
          RemainingTime(session: session)
        }
      } else if player.timeline == nil {
        LiveLabel(symbol: "circle.fill", isAtEdge: true)
      } else {
        // Whoever stopped a broadcast for a moment is behind it, and needs the way back.
        LiveButton(player: player)
      }
    }
    .playbackCoordinates()
    .frame(minHeight: TimelineBar.height)
    .opacity(isKnown ? 1 : 0)
    .font(.subheadline.weight(.medium).monospacedDigit())
  }

  private var frames: FrameIndex? {
    session.player.isLive || session.isMusic ? nil : session.frameIndex
  }

  /// Whether the source said by now if it has a timeline.
  private var isKnown: Bool {
    if session.player.isLive { return session.keepsPast != nil }
    return session.player.timeline != nil || session.isFile
  }
}

private struct ElapsedTime: View {
  let session: Session
  let frames: FrameIndex?
  @State private var second: TimeInterval?

  var body: some View {
    let player = session.player
    Group {
      if let frames, session.showsFrames {
        FramePosition(session: session, frames: frames)
      } else {
        let time = session.scrubbing.time ?? second ?? player.clock.time
        Button {
          if frames == nil { session.asksForTime = true } else { session.showsFrames = true }
        } label: {
          Text(Timecode.text(time, in: player.duration))
        }
        .help(
          frames == nil
            ? KeyBindings.menuHelp(.macGoToTime, "⌘J") : String(localized: .macShowFrameNumbers)
        )
        .accessibilityLabel(String(localized: .macPosition))
        .accessibilityValue(Timecode.spoken(time))
        .background { ClockWatch(clock: player.clock, step: 1, time: $second) }
      }
    }
    .buttonStyle(.plain)
    .disabled(!session.canSeek)
    .frame(minWidth: 34, alignment: .trailing)
    .fixedSize()
    .contextMenu {
      Button(String(localized: .macGoToTime), systemImage: "clock") { session.asksForTime = true }
    }
    .accessibilityAction(named: Text(.macGoToTime)) { session.asksForTime = true }
  }
}

private struct FramePosition: View {
  let session: Session
  let frames: FrameIndex
  @State private var number: Int?

  var body: some View {
    let time = session.scrubbing.time ?? session.player.clock.time
    let value = number?.formatted(.number.grouping(.never)) ?? "–"
    Button {
      session.showsFrames = false
    } label: {
      // The timeline must not move under the pointer at powers of ten.
      Text(.macFrameNumber(frames.count.formatted(.number.grouping(.never)))).hidden()
        .overlay(alignment: .trailing) { Text(.macFrameNumber(value)) }
        .contentShape(.rect)
    }
    .help(String(localized: .macShowElapsedTime))
    .accessibilityLabel(String(localized: .macFramePosition))
    .accessibilityValue(number?.formatted() ?? String(localized: .macLoading))
    .task(id: time) {
      let frame = await frames.number(at: time)
      if !Task.isCancelled { number = frame }
    }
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
