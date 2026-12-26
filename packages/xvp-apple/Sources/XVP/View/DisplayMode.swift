import SwiftUI

extension EnvironmentValues {
  @Entry var matchesDisplayMode = false
}

extension View {
  /// Ask the television for the frame rate and the brightness of each ``PlayerView`` in
  /// here. Use it for one film on the whole screen, because the television goes black
  /// for a moment. The viewer decides in the settings whether that happens at all.
  ///
  /// It does something on Apple TV only.
  public func matchesDisplayMode(_ matches: Bool = true) -> some View {
    environment(\.matchesDisplayMode, matches)
  }
}

#if os(tvOS)
  import AVKit

  /// Tells the television what the pictures are.
  struct DisplayMode: View {
    let player: Player
    @Environment(\.matchesDisplayMode) private var matches
    @Environment(\.scenePhase) private var phase

    var body: some View {
      if matches {
        if let renderer = player.classic?.software {
          TVDisplayHint(profile: renderer.displayProfile).id(ObjectIdentifier(renderer))
        } else {
          TVDisplayHost(criteria: phase == .active ? criteria : nil).accessibilityHidden(true)
        }
      }
    }

    private var criteria: AVDisplayCriteria? {
      guard let format = player.pictureFormat, let rate = format.frameRate, rate <= 61 else {
        return nil
      }
      return AVDisplayCriteria(refreshRate: Float(rate), formatDescription: format.description)
    }
  }
#endif
