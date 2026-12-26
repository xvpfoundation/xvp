import Foundation

/// What a pinch does in full screen. Fingers that spread make the picture larger, and a pinch of
/// the whole picture leaves the full screen.
nonisolated struct Pinch {
  enum Step: Equatable {
    case nothing, leaves
    /// - Parameter arrives: Whether the picture came to a size that matters just now.
    case zooms(Double, arrives: Bool)
  }

  /// Nobody leaves by accident with less than this, however slow the fingers are.
  private static let leaving = -0.1
  private var zoom: Double
  /// Whoever made the picture larger wants all of it back first, and not a window. Nil for them.
  private var closing: Double?
  /// Twice as large is about as far as 200 points.
  private var detents = Detents(scale: 200)

  init(zoom: Double, at time: TimeInterval) {
    self.zoom = zoom
    closing = zoom > 1 ? nil : 0
    _ = detents.move(to: zoom, at: time, stops: [zoom])
  }

  /// - Parameters:
  ///   - magnification: How much the fingers spread since the last time, as the system says it.
  ///   - filling: The zoom at which the black bars are gone.
  mutating func move(
    by magnification: Double, at time: TimeInterval, filling: Double, isFree: Bool = false
  ) -> Step {
    let old = zoom
    let zooms = PictureSettings.zooms
    zoom = min(max(zoom * (1 + magnification), zooms.lowerBound), zooms.upperBound)
    if zoom > 1.02 { closing = nil }
    if let way = closing {
      closing = way + magnification
      if way + magnification < Self.leaving { return .leaves }
    }
    guard zoom != old || zoom > 1 else { return .nothing }
    let rest = detents.move(
      to: zoom, at: time, stops: [1, filling].filter(zooms.contains), isFree: isFree)
    return .zooms(rest.value, arrives: rest.arrives)
  }
}
