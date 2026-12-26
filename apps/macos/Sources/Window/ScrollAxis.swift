import CoreGraphics

/// Decides whether two fingers go sideways or up and down. They keep their direction until
/// they leave the trackpad, although nobody draws a straight line.
nonisolated struct ScrollAxis {
  enum Direction { case horizontal, vertical }

  private(set) var direction: Direction?
  private var travel = CGSize.zero
  /// A shorter way says nothing yet.
  private static let threshold: CGFloat = 4

  /// Returns how far to go, once the direction is clear.
  mutating func add(_ x: CGFloat, _ y: CGFloat) -> CGFloat? {
    if direction == nil {
      travel.width += x
      travel.height += y
      let (across, along) = (abs(travel.width), abs(travel.height))
      guard max(across, along) >= Self.threshold else { return nil }
      direction = across > along ? .horizontal : .vertical
      return direction == .horizontal ? travel.width : travel.height
    }
    return direction == .horizontal ? x : y
  }
}
