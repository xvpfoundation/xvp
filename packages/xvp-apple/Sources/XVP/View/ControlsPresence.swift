import Observation
import SwiftUI

/// Whether the controls of a view are there. They go by themselves while the player plays.
@MainActor @Observable final class ControlsPresence {
  private(set) var isVisible = true
  /// Whether there is anything to show and to hide.
  let hasControls: Bool
  /// Where the controls at the bottom begin, in the space of the view. Nil if nobody says.
  var barTop: CGFloat?
  /// Somebody drags the timeline. The preview needs the room above it.
  var isScrubbing = false {
    didSet { if isScrubbing != oldValue { isHeld = isScrubbing } }
  }
  /// Somebody holds the timeline, or reads a menu.
  @ObservationIgnored var isHeld = false {
    didSet { if isHeld != oldValue { show() } }
  }
  /// Whether they go by themselves. Those that a viewer sent away do not come back when the
  /// video goes on.
  @ObservationIgnored var hides = false {
    didSet { if hides != oldValue, isVisible || !hides { show() } }
  }
  /// Whether a viewer can send them away. That also makes sense while the video is paused.
  @ObservationIgnored var canBeDismissed = false {
    didSet { if oldValue, !canBeDismissed { show() } }
  }
  @ObservationIgnored private var leaving: Task<Void, Never>?

  init(hasControls: Bool = true) { self.hasControls = hasControls }

  /// Show the controls, and count from here again.
  func show(for time: Duration = .seconds(3)) {
    if !isVisible { isVisible = true }
    leaving?.cancel()
    guard hides, !isHeld else { return }
    leaving = Task { [weak self] in
      try? await Task.sleep(for: time)
      if !Task.isCancelled { self?.hide() }
    }
  }

  private func hide() {
    if isVisible, hides, !isHeld { isVisible = false }
  }

  /// Hide them for a viewer who asks for that, whatever they do now.
  func dismiss() {
    isHeld = false
    leaving?.cancel()
    if isVisible, canBeDismissed { isVisible = false }
  }

  func toggle() { isVisible ? dismiss() : show() }
}

extension CoordinateSpaceProtocol where Self == NamedCoordinateSpace {
  /// The space of a ``PlayerView``.
  static var player: Self { .named("xvp.player") }
}

/// Tells how much room controls at the bottom take, so that subtitles stay above them.
struct BottomControls: ViewModifier {
  @Environment(ControlsPresence.self) private var presence: ControlsPresence?

  func body(content: Content) -> some View {
    content
      .onGeometryChange(for: CGFloat.self) {
        $0.frame(in: .player).minY
      } action: {
        presence?.barTop = $0
      }
      .onDisappear { presence?.barTop = nil }
  }
}

/// Fades the controls, and notices whoever asks for them.
struct ControlsLayer<Controls: View>: View {
  let player: Player
  let controls: Controls
  @Environment(ControlsPresence.self) private var presence
  @Environment(\.accessibilityVoiceOverEnabled) private var hasVoiceOver
  @Environment(\.accessibilitySwitchControlEnabled) private var hasSwitchControl
  #if os(tvOS)
    @State private var scan = XVPRemoteScan()
    @FocusState private var isWaitingForPress: Bool
  #endif

  var body: some View {
    ZStack {
      #if os(tvOS)
        if !presence.isVisible, presence.hasControls {
          // Something has to have the focus, or no press arrives.
          Button {
            player.togglePlayback()
            presence.show()
          } label: {
            Color.clear.contentShape(.rect)
          }
          .buttonStyle(PlainFocusStyle())
          .focused($isWaitingForPress)
          // A viewer who looks for another place has to see it first.
          .onRemote(isActive: isWaitingForPress) {
            if player.isPlaying { scan.move($0, player) }
            presence.show()
          } swipe: { _, _ in
            presence.show()
          }
          .accessibilityHidden(true)
        }
        controls
          .opacity(presence.isVisible ? 1 : 0)
          .disabled(!presence.isVisible)
      #else
        // Behind the controls, so that a button gets its touch first.
        Color.clear.contentShape(.rect)
          #if os(iOS)
            .onTapGesture { presence.toggle() }
          #else
            .onTapGesture { presence.show() }
          #endif
          .accessibilityHidden(true)
        controls
          .opacity(presence.isVisible ? 1 : 0)
          .allowsHitTesting(presence.isVisible)
          // They stay for as long as somebody uses them.
          .simultaneousGesture(
            DragGesture(minimumDistance: 0)
              .onChanged { _ in presence.show() }
              .onEnded { _ in presence.show() })
      #endif
      // Without the controls, a viewer should still see why nothing moves.
      if !presence.isVisible, controls is PlayerControls {
        WaitingIndicator(player: player)
      }
    }
    .animation(.easeInOut(duration: 0.2), value: presence.isVisible)
    #if os(macOS)
      .onContinuousHover { if case .active = $0 { presence.show() } }
    #elseif os(tvOS)
      .onPlayPauseCommand {
        presence.isScrubbing ? player.pressPlay() : player.togglePlayback()
        presence.show()
      }
      // The first press on Back only takes the controls away.
      .onExitCommand(
        perform: presence.isVisible && canBeDismissed && presence.hasControls
          ? { presence.dismiss() } : nil
      )
      .onChange(of: presence.isVisible) { isWaitingForPress = !presence.isVisible }
    #endif
    .onChange(of: canBeDismissed, initial: true) { presence.canBeDismissed = canBeDismissed }
    .onChange(of: hides, initial: true) { presence.hides = hides }
    // A viewer should know what this is, and that it can be left.
    .onChange(of: player.interstitial.map { [$0.id, "\($0.index)", "\($0.offersSkip)"] }) {
      presence.show()
    }
  }

  private var hides: Bool { player.status == .playing && canBeDismissed }

  private var canBeDismissed: Bool {
    guard !hasVoiceOver, !hasSwitchControl else { return false }
    return switch player.status {
    case .playing, .paused, .buffering, .reconnecting: true
    // Whoever sees one of these wants to do something about it.
    case .idle, .loading, .ended, .failed: false
    }
  }
}
