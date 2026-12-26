import AppKit

/// Lets a value rest at places that matter, such as the start of a chapter, while a hand moves
/// it slowly.
nonisolated struct Detents {
  struct Rest: Equatable {
    var value: Double
    /// Whether it came to this place just now.
    var arrives = false
  }

  /// How close the hand has to come, and how far it has to go to get away, in points.
  private static let reach = 4.0
  private static let release = 6.0
  /// A place that let go takes hold again after this much distance. So a hand gets to
  /// everything that is right next to it.
  private static let clearance = 14.0
  /// Nobody who is faster looks for a place, in points per second.
  private static let fastest = 150.0

  /// How many points one step of the value is on the screen.
  private let scale: Double
  private var held: Double?
  /// The places that the hand comes from.
  private var passed: [Double] = []
  private var last: (value: Double, time: TimeInterval)?
  private var speed = 0.0

  init(scale: Double) { self.scale = scale }

  /// Returns where the value is, if the hand is here. The first call says where the hand
  /// begins, and it rests nowhere yet.
  mutating func move(
    to value: Double, at time: TimeInterval = ProcessInfo.processInfo.systemUptime,
    stops: [Double], isFree: Bool = false
  ) -> Rest {
    defer { last = (value, time) }
    guard let last else {
      passed = stops.filter { points($0, value) <= Self.clearance }
      return Rest(value: value)
    }
    speed = (speed + points(value, last.value) / max(time - last.time, 0.001)) / 2
    if let held {
      if !isFree, points(held, value) <= Self.release { return Rest(value: held) }
      passed.append(held)
      self.held = nil
    }
    passed = passed.filter { points($0, value) <= Self.clearance }
    let near = stops.filter { stop in !passed.contains { points($0, stop) < 1 } }
      .min { points($0, value) < points($1, value) }
    guard !isFree, speed <= Self.fastest, let near, points(near, value) <= Self.reach else {
      return Rest(value: value)
    }
    held = near
    return Rest(value: near, arrives: true)
  }

  private func points(_ one: Double, _ other: Double) -> Double { abs(one - other) * scale }
}

/// Notices once that a value came to the end of its range.
nonisolated struct Limit {
  private var isArmed = false

  /// - Parameter slack: How far the value has to be from both ends before it can arrive there
  ///   again. Otherwise a trembling hand would arrive all the time.
  mutating func arrives(
    at value: Double, from old: Double, in range: ClosedRange<Double>, slack: Double
  ) -> Bool {
    let middle = { $0 > range.lowerBound + slack && $0 < range.upperBound - slack }
    if middle(old) || middle(value) { isArmed = true }
    guard isArmed, value <= range.lowerBound || value >= range.upperBound else { return false }
    isArmed = false
    return true
  }
}

/// Taps the finger that lies on the trackpad. It is only for something that the finger itself
/// moved to where it belongs, and that can be seen as well.
enum Haptics {
  static func align(_ preferences: Preferences = .shared) {
    guard preferences.givesTaps else { return }
    // The system waits for the picture that shows it.
    NSHapticFeedbackManager.defaultPerformer.perform(.alignment, performanceTime: .default)
  }
}

extension NSEvent {
  /// The Command key moves things without stops, as in other apps.
  static var isFree: Bool { modifierFlags.contains(.command) }
}
