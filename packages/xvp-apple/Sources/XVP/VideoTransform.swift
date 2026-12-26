import SwiftUI
import XVPBridge

/// Framing for the inline sample-buffer view. Independent of the transport
/// controls, external caption overlay, original samples and snapshots.
public struct XVPVideoTransform: Sendable, Equatable {
  /// Turns of 90 degrees, from 0 to 3.
  public let clockwiseQuarterTurns: Int
  /// Whether left and right change places after the turn.
  public let mirrored: Bool
  /// The zoom, from 1 to 8.
  public let zoom: Double
  /// How far the picture moves to the right, from -1 to 1.
  public let panX: Double
  /// How far the picture moves down, from -1 to 1.
  public let panY: Double
  private let matrix: CGAffineTransform

  /// Rotate first, then mirror horizontally on the display. Zoom is 1...8.
  /// Pan moves the picture from -1 to +1 across the available crop on each
  /// display axis. Positive offsets move it right and down.
  public init?(
    clockwiseQuarterTurns turns: Int = 0, mirrored: Bool = false,
    zoom: Double = 1, panX: Double = 0, panY: Double = 0
  ) {
    let m = xvp_apple_v1_viewport(Int32(turns % 4), mirrored ? 1 : 0, zoom, panX, panY)
    guard m.a != 0 || m.b != 0 else { return nil }
    clockwiseQuarterTurns = (turns % 4 + 4) % 4
    self.mirrored = mirrored
    self.zoom = zoom
    self.panX = panX
    self.panY = panY
    matrix = CGAffineTransform(a: m.a, b: m.b, c: m.c, d: m.d, tx: m.x, ty: m.y)
  }

  func geometry(in size: CGSize) -> (CGSize, CGAffineTransform) {
    let bounds =
      clockwiseQuarterTurns.isMultiple(of: 2)
      ? size : CGSize(width: size.height, height: size.width)
    var transform = matrix
    transform.tx *= size.width
    transform.ty *= size.height
    #if os(macOS)
      // The unflipped AppKit layer uses an upward Y axis. Convert both
      // source and destination so a clockwise turn stays clockwise.
      transform.b = -transform.b
      transform.c = -transform.c
      transform.ty = -transform.ty
    #endif
    return (bounds, transform)
  }
}

extension XVPVideoTransform {
  /// The same picture larger or smaller, as a pinch and a drag want it.
  ///
  /// - Parameters:
  ///   - point: What stays where it is, such as the place below the fingers.
  ///   - way: How far to move it after that, as a share of the view.
  ///   - picture: The share of the view that the whole picture covers without zoom. The bars
  ///     beside it stay outside if the picture is large enough.
  public func zoomed(
    to zoom: Double, around point: UnitPoint = .center, movedBy way: CGSize = .zero,
    picture: CGSize = CGSize(width: 1, height: 1)
  ) -> Self {
    let new = xvp_apple_v1_reframe(
      XVPFraming(zoom: self.zoom, x: panX, y: panY),
      XVPFramingChange(
        zoom: zoom, point_x: point.x - 0.5, point_y: point.y - 0.5, by_x: way.width,
        by_y: way.height, width: picture.width, height: picture.height))
    return Self(
      clockwiseQuarterTurns: clockwiseQuarterTurns, mirrored: mirrored, zoom: new.zoom,
      panX: new.x, panY: new.y) ?? self
  }
}
