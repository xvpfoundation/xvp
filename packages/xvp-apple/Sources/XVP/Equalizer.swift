import Foundation

/// Octave-band gains in whole decibels. The whole sound gets quieter by as much as the gains
/// raise a tone at most, so that loud audio does not distort.
public struct XVPEqualizer: Encodable, Sendable, Equatable {
  /// The center of each band in hertz, in the order of ``gains``.
  public static let frequencies: [Double] = [
    31.25, 62.5, 125, 250, 500, 1000, 2000, 4000, 8000, 16000,
  ]
  /// Changes nothing.
  public static let flat = Self([0, 0, 0, 0, 0, 0, 0, 0, 0, 0])
  /// Raises the bands of 1000 to 4000 Hz, where speech is, and lowers the bass.
  public static let dialogue = Self([-6, -5, -4, -2, 0, 1, 3, 2, 0, -2])
  /// Raises the four lowest bands.
  public static let bass = Self([4, 5, 3, 1, 0, 0, 0, 0, 0, 0])
  /// Decibels for each band, from -12 to 12.
  public let gains: [Int8]

  /// Provide one gain per frequency, from −12 to +12 dB.
  public init?(gains: [Int8]) {
    guard gains.count == Self.frequencies.count, gains.allSatisfy({ (-12...12).contains($0) })
    else { return nil }
    self.gains = gains
  }

  private init(_ gains: [Int8]) { self.gains = gains }

  /// Writes ``gains`` alone, as a list of numbers.
  public func encode(to encoder: Encoder) throws {
    var container = encoder.singleValueContainer()
    try container.encode(gains)
  }
}
