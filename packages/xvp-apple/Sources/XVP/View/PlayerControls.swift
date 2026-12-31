import AVKit
import SwiftUI

/// The controls that ``PlayerView`` shows unless an application brings its own.
///
/// They fit the platform: large buttons for a finger, a bar and keys for a Mac, and a
/// timeline for the remote of an Apple TV. After a failure they say what is wrong.
public struct PlayerControls: View {
  private let player: Player

  public init(_ player: Player) { self.player = player }

  /// The controls of this platform, or what is wrong after a failure.
  public var body: some View {
    if case .failed(let error) = player.status {
      FailureMessage(error: error, retry: player.play)
    } else {
      #if os(tvOS)
        RemoteControls(player: player)
      #else
        VStack(spacing: 0) {
          Spacer(minLength: 0)
          ControlBar(player: player)
        }
        .overlay { CenterControls(player: player) }
        .modifier(PlaybackKeys(player: player))
      #endif
    }
  }
}

/// Why nothing plays, in the language of the viewer.
private struct FailureMessage: View {
  let error: PlaybackError
  let retry: () -> Void
  @Environment(\.locale) private var locale

  var body: some View {
    VStack(spacing: 12) {
      Image(systemName: "play.slash").font(.largeTitle).foregroundStyle(.secondary)
        .accessibilityHidden(true)
      Text(verbatim: ErrorLabels.text(error.reason, locale)).multilineTextAlignment(.center)
      Button(PlaybackStrings(locale)("transport.retry"), action: retry)
        #if os(macOS)
          .keyboardShortcut(.defaultAction)
        #endif
    }
    .foregroundStyle(.white)
    .padding()
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    .environment(\.colorScheme, .dark)
  }
}

#if !os(tvOS)
  /// What is in the middle of the picture, whatever is at the edges of the screen. In a small
  /// view it moves up, so that the bar stays free.
  private struct CenterControls: View {
    let player: Player
    @Environment(ControlsPresence.self) private var presence: ControlsPresence?

    var body: some View {
      GeometryReader { area in
        let bar = presence?.barTop.map { $0 - area.frame(in: .player).minY }
        let bottom = bar ?? area.size.height
        let side = min(64, max(32, bottom - 16))
        ZStack {
          #if os(iOS)
            TouchTransport(player: player, side: side)
              .opacity(presence?.isScrubbing == true ? 0 : 1)
              .animation(.easeOut(duration: 0.15), value: presence?.isScrubbing)
          #endif
          WaitingIndicator(player: player)
        }
        .position(
          x: area.size.width / 2, y: min(area.size.height / 2, bottom - side / 2 - 8))
      }
      .ignoresSafeArea()
    }
  }
#endif

/// Turns while media is on its way.
struct WaitingIndicator: View {
  let player: Player
  @Environment(\.locale) private var locale

  var body: some View {
    switch player.status {
    case .loading, .buffering, .reconnecting:
      ProgressView().controlSize(.large).tint(.white).allowsHitTesting(false)
        .accessibilityLabel(Text(verbatim: ControlLabels(locale).loading))
    case .idle, .paused, .playing, .ended, .failed: EmptyView()
    }
  }
}

/// A material behind controls: glass where the system has it.
struct ControlBackground: ViewModifier {
  var isCircle = false

  func body(content: Content) -> some View {
    let shape: AnyShape = isCircle ? AnyShape(.circle) : AnyShape(.rect(cornerRadius: 22))
    if #available(iOS 26, macOS 26, tvOS 26, *) {
      content.glassEffect(.regular, in: shape)
    } else {
      content.background(.ultraThinMaterial, in: shape)
    }
  }
}

/// Play, pause, or play once more.
struct PlayButton: View {
  let player: Player
  @Environment(\.locale) private var locale

  var body: some View {
    let hasEnded = player.status == .ended
    Button(
      ControlLabels(locale).transport(playing: player.isPlaying, ended: hasEnded),
      systemImage: player.isPlaying
        ? "pause.fill" : hasEnded ? "arrow.counterclockwise" : "play.fill"
    ) { player.togglePlayback() }
    .contentTransition(.symbolEffect(.replace))
  }
}

/// Go back or forward as far as the buttons of the system do.
struct SkipButton: View {
  let player: Player
  let direction: FloatingPointSign
  @Environment(\.locale) private var locale

  var body: some View {
    let seconds = direction == .minus ? -player.skipInterval : player.skipInterval
    Button(
      ControlLabels(locale).skip(by: seconds), systemImage: Self.symbol(for: seconds)
    ) { player.skip(by: seconds) }
    .disabled(player.timeline == nil)
  }

  /// The arrow with the number in it, if the system has one.
  static func symbol(for seconds: TimeInterval) -> String {
    let arrow = seconds < 0 ? "gobackward" : "goforward"
    let numbers: Set<TimeInterval> = [5, 10, 15, 30, 45, 60, 75, 90]
    return numbers.contains(abs(seconds)) ? "\(arrow).\(Int(abs(seconds)))" : arrow
  }
}

struct MuteButton: View {
  let player: Player
  @Environment(\.locale) private var locale

  var body: some View {
    let labels = ControlLabels(locale)
    Button(
      player.isMuted ? labels.unmute : labels.mute,
      systemImage: player.isMuted ? "speaker.slash.fill" : "speaker.wave.2.fill"
    ) { player.isMuted.toggle() }
    .contentTransition(.symbolEffect(.replace))
  }
}

struct PictureInPictureButton: View {
  let window: PictureInPicture
  @Environment(\.locale) private var locale

  var body: some View {
    if window.isPossible || window.isActive {
      let labels = ControlLabels(locale)
      Button(
        window.isActive ? labels.exitPip : labels.enterPip,
        systemImage: window.isActive ? "pip.exit" : "pip.enter"
      ) { window.toggle() }
    }
  }
}

#if !os(tvOS)
  /// The timeline with everything that a viewer needs now and then, or what is left of it
  /// during a break.
  struct ControlBar: View {
    let player: Player
    @Environment(ControlsPresence.self) private var presence: ControlsPresence?

    var body: some View {
      Group {
        #if os(macOS)
          if Outputs.inQuickLook {
            HStack(spacing: 8) {
              PlayButton(player: player).labelStyle(.iconOnly)
              PlayerTimeline(player)
              PositionText(player: player)
            }
          } else {
            bar
          }
        #else
          bar
        #endif
      }
      .buttonStyle(BarButtonStyle())
      .padding(.horizontal, 12).padding(.vertical, 6)
      .foregroundStyle(.white)
      #if os(iOS)
        // A finger that misses a button must not take the controls away.
        .background {
          Color.clear.contentShape(.rect).onTapGesture { presence?.show() }
          .accessibilityHidden(true)
        }
      #endif
      .modifier(ControlBackground())
      .modifier(BottomControls())
      .environment(\.colorScheme, .dark)
      // Beyond this, holding a button shows it large in the middle of the screen.
      .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
      .padding(12)
    }

    @ViewBuilder private var bar: some View {
      if let item = player.interstitial {
        InterstitialBar(player: player, item: item)
      } else {
        StreamBar(player: player)
      }
    }
  }

  private struct InterstitialBar: View {
    let player: Player
    let item: Interstitial

    var body: some View {
      VStack(spacing: 6) {
        HStack(spacing: 4) {
          HStack(spacing: 4) {
            #if os(macOS)
              PlayButton(player: player)
            #endif
            MuteButton(player: player)
            #if os(macOS)
              VolumeSlider(player: player)
            #endif
          }
          .labelStyle(.iconOnly)
          InterstitialText(item: item)
          Spacer(minLength: 8)
          SkipInterstitialButton(player: player, item: item)
        }
        InterstitialRail(item: item).padding(.bottom, 6)
      }
    }
  }

  private struct StreamBar: View {
    let player: Player

    var body: some View {
      VStack(spacing: 2) {
        PlayerTimeline(player)
        HStack(spacing: 4) {
          #if os(macOS)
            PlayButton(player: player)
            SkipButton(player: player, direction: .minus)
            SkipButton(player: player, direction: .plus)
            MuteButton(player: player)
            VolumeSlider(player: player)
          #else
            MuteButton(player: player)
          #endif
          PositionText(player: player).layoutPriority(1)
          Spacer(minLength: 0)
          SettingsMenu(player: player)
          #if os(iOS)
            OutputButton(showsVideo: player.activeRoute == .system || player.mayGoToTelevision)
              .frame(width: 44, height: 44)
          #endif
          PictureInPictureButton(window: player.pictureInPicture)
        }
        .labelStyle(.iconOnly)
      }
      // The buttons are where they are on every player, like the line above them.
      .environment(\.layoutDirection, .leftToRight)
    }
  }

  #if os(iOS)
    /// Asks where to play: headphones, speakers, or a television. The system names it for
    /// people who do not see it.
    struct OutputButton: UIViewRepresentable {
      /// The system can only send a picture that its own player shows, or could.
      let showsVideo: Bool

      func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView()
        picker.tintColor = .white
        return picker
      }

      func updateUIView(_ picker: AVRoutePickerView, context: Context) {
        picker.prioritizesVideoDevices = showsVideo
      }
    }
  #endif

  struct BarButtonStyle: ButtonStyle {
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
      configuration.label
        .font(.body.weight(.semibold))
        .frame(minWidth: side, minHeight: side)
        .contentShape(.rect)
        .opacity(!isEnabled ? 0.35 : configuration.isPressed ? 0.6 : 1)
        .accessibilityShowsLargeContentViewer()
    }

    private var side: CGFloat {
      #if os(macOS)
        32
      #else
        44
      #endif
    }
  }

  /// Where the player is, and how long the source is or how far behind live.
  struct PositionText: View {
    let player: Player
    @Environment(\.locale) private var locale

    var body: some View {
      if player.isLive, player.timeline == nil {
        // There is nowhere to go, so this is no button.
        Text(verbatim: ControlLabels(locale).live).font(.callout).bold().lineLimit(1)
      } else if let timeline = player.timeline {
        let time = player.previewTime ?? player.clock.time
        Group {
          if timeline.isLive {
            LiveButton(player: player, isAtEdge: time >= timeline.liveEdge - 5)
          } else {
            let range = timeline.seekableRange
            let position = Text(verbatim: Stamp.text(time - range.lowerBound))
            // The length goes first where there is no room for both, and then the position.
            ViewThatFits(in: .horizontal) {
              HStack(spacing: 6) {
                position
                Text(verbatim: "/").opacity(0.5)
                Text(verbatim: Stamp.text(range.upperBound - range.lowerBound)).opacity(0.7)
              }
              position
              Color.clear.frame(width: 0, height: 0)
            }
          }
        }
        .font(.callout.monospacedDigit())
        .lineLimit(1)
        .accessibilityHidden(!timeline.isLive)
      }
    }
  }

  private struct LiveButton: View {
    let player: Player
    let isAtEdge: Bool
    @Environment(\.locale) private var locale

    var body: some View {
      let labels = ControlLabels(locale)
      Button {
        player.seekToLive()
      } label: {
        HStack(spacing: 5) {
          Circle().fill(isAtEdge ? .red : .gray).frame(width: 8, height: 8)
          Text(verbatim: labels.live).font(.callout.bold())
        }
      }
      .disabled(isAtEdge)
      .accessibilityLabel(isAtEdge ? labels.live : labels.goLive)
    }
  }
#endif

#if os(macOS)
  private struct VolumeSlider: View {
    @Bindable var player: Player
    @Environment(\.locale) private var locale

    var body: some View {
      Slider(value: $player.volume, in: 0...1) { Text(verbatim: MenuLabels(locale).volume) }
        .labelsHidden().controlSize(.mini).tint(.white)
        .frame(width: 76)
        .opacity(player.isMuted ? 0.4 : 1)
    }
  }
#endif

#if os(iOS)
  /// Large buttons in the middle, where a thumb is.
  private struct TouchTransport: View {
    let player: Player
    let side: CGFloat

    var body: some View {
      HStack(spacing: 28) {
        let isStream = player.interstitial == nil
        if isStream {
          SkipButton(player: player, direction: .minus).font(.title2.weight(.semibold))
        }
        PlayButton(player: player).font(.largeTitle)
        if isStream { SkipButton(player: player, direction: .plus).font(.title2.weight(.semibold)) }
      }
      .labelStyle(.iconOnly)
      .buttonStyle(RoundButtonStyle(side: side))
      .opacity(isWaiting ? 0 : 1)
      .environment(\.colorScheme, .dark)
      .environment(\.layoutDirection, .leftToRight)
      .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }

    private var isWaiting: Bool {
      switch player.status {
      case .idle, .loading, .failed: true
      case .paused, .playing, .buffering, .reconnecting, .ended: false
      }
    }
  }

  private struct RoundButtonStyle: ButtonStyle {
    let side: CGFloat

    func makeBody(configuration: Configuration) -> some View {
      configuration.label
        .foregroundStyle(.white)
        .frame(width: side, height: side)
        .modifier(ControlBackground(isCircle: true))
        .contentShape(.circle)
        .scaleEffect(configuration.isPressed ? 0.92 : 1)
    }
  }
#endif

#if !os(tvOS)
  /// The keys that people expect: space, the arrows, M, and a point or a comma for one
  /// picture more or less. The arrows go 5 seconds, because people press them many times.
  struct PlaybackKeys: ViewModifier {
    let player: Player
    @Environment(ControlsPresence.self) private var presence: ControlsPresence?
    @FocusState private var hasFocus: Bool

    func body(content: Content) -> some View {
      content
        .focusable()
        .focusEffectDisabled()
        .focused($hasFocus)
        .onAppear { hasFocus = true }
        .onKeyPress(phases: [.down, .repeat]) { press in
          // Those belong to the application. A Mac also marks the arrows, and Caps Lock.
          guard press.modifiers.isDisjoint(with: [.command, .option, .control, .shift]) else {
            return .ignored
          }
          guard act(on: press.key, isRepeated: press.phase == .repeat) else { return .ignored }
          presence?.show()
          return .handled
        }
    }

    private func act(on key: KeyEquivalent, isRepeated: Bool) -> Bool {
      switch key {
      case .leftArrow: player.skip(by: -5)
      case .rightArrow: player.skip(by: 5)
      case .upArrow: player.volume += 0.05
      case .downArrow: player.volume -= 0.05
      case ".": player.step(.forward)
      case ",": player.step(.backward)
      // Holding these down must not flicker between two states.
      case .space, "k": if !isRepeated { player.togglePlayback() }
      case "m": if !isRepeated { player.isMuted.toggle() }
      default: return false
      }
      return true
    }
  }
#endif
