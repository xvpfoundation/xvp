import Foundation

/// Foreground Core Animation callbacks since the latest rate or host change.
/// Callback intervals do not establish panel refresh or frame presentation.
public struct XVPDisplayTiming: Sendable {
  /// Rate inferred from consecutive measured video timestamps by the reader.
  public internal(set) var sourceFPS: Float = 0
  /// Core Animation timing hint after adjusting for playback speed.
  public internal(set) var preferredHz: Float = 0
  /// How many callbacks came since the latest change.
  public internal(set) var callbacks = 0
  /// Average callback frequency, available after the second callback.
  public var observedHz: Double? {
    guard let first, let last, last > first else { return nil }
    return Double(callbacks - 1) / (last - first)
  }
  /// Longest interval between callback timestamps, in seconds.
  public internal(set) var longestInterval: TimeInterval = 0
  private var first: Double?
  private var last: Double?

  // Aim for an integral number of callbacks per picture. Core Animation chooses
  // the available rate. Withhold hints for ambiguous video.
  static func preference(_ fps: Float, speed: Float) -> Float? {
    let effective = fps * speed
    guard (0.5...2).contains(speed), (10...120).contains(effective) else { return nil }
    return max(40, effective * (40 / effective).rounded(.up))
  }

  mutating func record(_ time: Double) {
    guard time.isFinite else { return }
    if let last {
      guard time > last else { return }
      longestInterval = max(longestInterval, time - last)
    } else {
      first = time
    }
    last = time
    callbacks += 1
  }
}
