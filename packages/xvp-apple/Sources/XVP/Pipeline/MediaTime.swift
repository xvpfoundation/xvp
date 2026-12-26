import CoreMedia

/// A moment or a length, counted in units that no common rate has to round.
///
/// Rust uses the same units, so a time crosses the bridge as a plain number.
struct MediaTime: Hashable, Comparable, Sendable {
  static let zero = Self(units: 0)
  /// Units per second: every film rate, sound rate and the clock of MPEG divide it.
  static let scale: Int32 = 705_600_000

  let units: Int64

  init(units: Int64) { self.units = units }

  /// Nil for a number that is no moment on a timeline.
  init?(seconds: Double) {
    guard seconds.isFinite, abs(seconds) < 1e10 else { return nil }
    units = Int64((seconds * Double(Self.scale)).rounded())
  }

  /// Nil for an invalid or endless time.
  init?(_ time: CMTime) {
    let scaled = time.convertScale(Self.scale, method: .roundTowardNegativeInfinity)
    guard scaled.isNumeric else { return nil }
    units = scaled.value
  }

  /// A number from Rust, where the lowest one stands for no time.
  init?(bridged: Int64) {
    guard bridged != .min else { return nil }
    units = bridged
  }

  var seconds: Double { Double(units) / Double(Self.scale) }
  var time: CMTime { CMTime(value: units, timescale: Self.scale) }

  static func < (left: Self, right: Self) -> Bool { left.units < right.units }
  static func - (left: Self, right: Self) -> Self { Self(units: left.units - right.units) }
}
