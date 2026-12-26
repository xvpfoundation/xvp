import AVFoundation
import SwiftUI

/// Shows a player, with its subtitles and with controls.
///
///     PlayerView(player)
///
/// Give it controls of your own, or none:
///
///     PlayerView(player) { MyControls(player: player) }
///     PlayerView(player) {}
///
/// Controls fade out while the player plays and nobody touches them.
public struct PlayerView<Controls: View>: View {
  private let player: Player
  private let controls: Controls
  @State private var presence = ControlsPresence(hasControls: Controls.self != EmptyView.self)

  public init(_ player: Player, @ViewBuilder controls: () -> Controls) {
    self.player = player
    self.controls = controls()
  }

  public init(_ player: Player) where Controls == PlayerControls {
    self.init(player) { PlayerControls(player) }
  }

  /// The picture, with the subtitles and the controls above it.
  public var body: some View {
    ZStack {
      PictureView(player: player)
      SubtitleLayer(player: player.overlay ?? player)
      ControlsLayer(player: player, controls: controls)
    }
    .background(.black)
    #if os(tvOS)
      .background { DisplayMode(player: player) }
    #endif
    .clipped()
    .coordinateSpace(.player)
    .environment(presence)
  }
}

/// How a picture fills a view of another shape.
public enum VideoScaling: Sendable, Hashable {
  /// Show all of it.
  case fit
  /// Leave no bars, and cut off what is too much.
  case fill
  /// Leave no bars, and distort it.
  case stretch

  var gravity: AVLayerVideoGravity {
    switch self {
    case .fit: .resizeAspect
    case .fill: .resizeAspectFill
    case .stretch: .resize
    }
  }
}

extension EnvironmentValues {
  @Entry var videoScaling = VideoScaling.fit
}

extension View {
  /// How each ``PlayerView`` in here fills its frame.
  public func videoScaling(_ scaling: VideoScaling) -> some View {
    environment(\.videoScaling, scaling)
  }
}

/// The picture alone.
struct PictureView: View {
  let player: Player
  @Environment(\.videoScaling) private var scaling
  @Environment(\.videoAspectRatio) private var ratio
  @Environment(\.videoTransform) private var transform
  @Environment(\.videoColors) private var colors
  @Environment(\.displayScale) private var displayScale

  var body: some View {
    let frame = PictureFrame(scaling: scaling, ratio: ratio, transform: transform)
    let colors = colors.valid
    PictureLayout(frame: frame) {
      if let surface = player.surface {
        SampleView(layer: surface.layer, gravity: frame.gravity).framed(transform)
          .onChange(of: ObjectIdentifier(surface.layer), initial: true) {
            player.pictureInPicture.attach(surface)
          }
      } else {
        Color.black
      }
      // The stream stays below, so it is there as soon as the break is over.
      if let overlay = player.overlay?.surface {
        SampleView(layer: overlay.layer, gravity: frame.gravity).framed(transform)
          .background(.black)
      }
    }
    .brightness(colors.brightness)
    .contrast(colors.contrast)
    .saturation(colors.saturation)
    .onGeometryChange(for: CGSize.self) {
      $0.size
    } action: { size in
      // More pixels than the screen has would only cost data.
      player.surfaceSize = (
        UInt32(clamping: Int(size.width * displayScale)),
        UInt32(clamping: Int(size.height * displayScale))
      )
    }
    .accessibilityHidden(true)
  }
}
