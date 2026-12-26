import AVFoundation
import SwiftUI

/// Changes to the colors of a picture on the screen.
///
/// They cost nothing while they are neutral. The small window and
/// ``Player/snapshot()`` keep the colors of the source.
public struct VideoColors: Sendable, Hashable {
  /// From -1 for black to 1 for white. 0 changes nothing.
  public var brightness: Double
  /// From 0 for an even gray to 2. 1 changes nothing.
  public var contrast: Double
  /// From 0 for black and white to 2. 1 changes nothing.
  public var saturation: Double

  public init(brightness: Double = 0, contrast: Double = 1, saturation: Double = 1) {
    self.brightness = brightness
    self.contrast = contrast
    self.saturation = saturation
  }

  /// The colors of the source.
  public static let original = VideoColors()

  /// The same, without values that no picture can have.
  var valid: VideoColors {
    func pick(_ value: Double, _ range: ClosedRange<Double>, or neutral: Double) -> Double {
      value.isFinite ? min(max(value, range.lowerBound), range.upperBound) : neutral
    }
    return VideoColors(
      brightness: pick(brightness, -1...1, or: 0), contrast: pick(contrast, 0...2, or: 1),
      saturation: pick(saturation, 0...2, or: 1))
  }
}

extension EnvironmentValues {
  @Entry var videoTransform: XVPVideoTransform?
  @Entry var videoAspectRatio: CGFloat?
  @Entry var videoColors = VideoColors.original
}

extension View {
  /// Turn, mirror or enlarge the picture of each ``PlayerView`` in here. Subtitles and
  /// controls stay upright. Nil shows the picture as it is.
  public func videoTransform(_ transform: XVPVideoTransform?) -> some View {
    environment(\.videoTransform, transform)
  }

  /// Show the picture of each ``PlayerView`` in here in this shape, for a source that says
  /// the wrong one. It is the width divided by the height, before the picture is turned.
  /// Nil believes the source.
  public func videoAspectRatio(_ ratio: CGFloat?) -> some View {
    environment(\.videoAspectRatio, ratio)
  }

  /// Change the colors of the picture of each ``PlayerView`` in here, and not those of
  /// subtitles and controls.
  public func videoColors(_ colors: VideoColors) -> some View {
    environment(\.videoColors, colors)
  }
}

/// Where a picture goes in a view.
struct PictureFrame: Equatable {
  var scaling = VideoScaling.fit
  /// The shape that somebody wants, before the picture is turned.
  var ratio: CGFloat?
  var transform: XVPVideoTransform?

  /// The shape on the screen. Nil if the layer finds it by itself.
  private var forced: CGFloat? {
    guard scaling != .stretch, let ratio, ratio.isFinite, ratio > 0 else { return nil }
    return isTurned ? 1 / ratio : ratio
  }

  private var isTurned: Bool { transform?.clockwiseQuarterTurns.isMultiple(of: 2) == false }

  /// A layer with a forced shape gets a frame of that shape, and fills it.
  var gravity: AVLayerVideoGravity { forced == nil ? scaling.gravity : .resize }

  /// The frame of the layer.
  func layer(in area: CGRect) -> CGRect {
    guard let forced, area.width > 0, area.height > 0 else { return area }
    let isWide = area.width / area.height > forced
    let size =
      isWide == (scaling == .fit)
      ? CGSize(width: area.height * forced, height: area.height)
      : CGSize(width: area.width, height: area.width / forced)
    return CGRect(
      x: area.midX - size.width / 2, y: area.midY - size.height / 2, width: size.width,
      height: size.height)
  }

  /// What a viewer sees of a picture of this size, without the bars around it.
  func visible(_ size: CGSize?, in area: CGRect) -> CGRect {
    guard scaling == .fit else { return area }
    if forced != nil { return layer(in: area) }
    guard var size, size.width > 0, size.height > 0 else { return area }
    if isTurned { size = CGSize(width: size.height, height: size.width) }
    return AVMakeRect(aspectRatio: size, insideRect: area)
  }
}

/// Gives the layers of a picture their frame. The views stay the same when it changes, so
/// the picture does not blink.
struct PictureLayout: Layout {
  let frame: PictureFrame

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    proposal.replacingUnspecifiedDimensions()
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    let place = frame.layer(in: bounds)
    for view in subviews { view.place(at: place.origin, proposal: ProposedViewSize(place.size)) }
  }
}
