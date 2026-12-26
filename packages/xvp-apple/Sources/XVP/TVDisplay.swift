#if os(tvOS)
  import AVKit
  import SwiftUI

  extension EnvironmentValues {
    @Entry var xvpMatchesTVDisplay = false
  }

  extension XVPPlayerView {
    /// Opt in before presenting full-screen video. Use this on one scene at
    /// a time. tvOS and the viewer's Match Content settings decide whether
    /// to switch the connected display. Leave inline previews opted out.
    public func matchesTVDisplay(_ enabled: Bool = true) -> some View {
      environment(\.xvpMatchesTVDisplay, enabled)
    }
  }

  /// The Rust reader already keeps a bounded history for frame stepping.
  /// Query that history periodically instead of retaining pictures in Swift.
  @Observable @MainActor
  final class TVDisplayProfile {
    private(set) var criteria: AVDisplayCriteria?
    @ObservationIgnored private(set) var rate: Float = 0
    @ObservationIgnored private var format: CMFormatDescription?
    @ObservationIgnored private var viewers = 0

    func begin() { viewers += 1 }
    func end() { viewers = max(0, viewers - 1) }

    func reset() {
      if criteria != nil { criteria = nil }
      rate = 0
      format = nil
    }

    var isActive: Bool { viewers > 0 }

    func submitted(_ buffer: CMSampleBuffer, rate nextRate: Float) {
      // Detect high-rate input for the callback probe without extending
      // the HDMI matching policy beyond the validated content rates.
      guard isActive, let nextFormat = buffer.formatDescription else { return }
      if nextRate > 60 {
        reset()
        return
      }
      // Ignore inconclusive windows (e.g. just after seeking). Dropping
      // back to the menu mode on every seek can blank an HDMI display.
      guard nextRate > 0, nextRate != rate || format != nextFormat else { return }
      rate = nextRate
      format = nextFormat
      criteria = AVDisplayCriteria(refreshRate: nextRate, formatDescription: nextFormat)
    }
  }

  struct TVDisplayHint: View {
    let profile: TVDisplayProfile
    @Environment(\.scenePhase) private var phase

    var body: some View {
      TVDisplayHost(criteria: phase == .active ? profile.criteria : nil)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .onAppear { profile.begin() }
        .onDisappear { profile.end() }
    }
  }
#endif
