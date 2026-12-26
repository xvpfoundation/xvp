#if os(tvOS)
  import Foundation
  import XVPBridge

  /// One focus session on an Apple TV timeline. Each move returns a preview
  /// without seeking. Start fresh when the viewer leaves the timeline.
  public struct XVPRemoteScan: Sendable {
    /// Where a press on the remote goes.
    public enum Direction: Sendable {
      /// Towards the start.
      case backward
      /// Towards the end.
      case forward
    }
    /// How far one press goes.
    public enum Interval: Int, CaseIterable, Sendable {
      /// 5 seconds.
      case five = 5
      /// 10 seconds.
      case ten = 10
      /// 15 seconds.
      case fifteen = 15
      /// 30 seconds.
      case thirty = 30
    }

    /// How far one press goes.
    public let interval: Interval
    /// Whether many fast presses in one direction go further each time. This needs an item of five
    /// minutes or more.
    public let accelerates: Bool
    private var last: ContinuousClock.Instant?
    private var direction: Direction?
    private var repeats = 0

    public init() { self.init(interval: .ten) }

    public init(interval: Interval, accelerates: Bool = true) {
      self.interval = interval
      self.accelerates = accelerates
    }

    /// Forget the repeat sequence without changing the viewer's settings.
    public mutating func reset() {
      last = nil
      direction = nil
      repeats = 0
    }

    /// Isolated moves use the selected interval. On long items, rapid moves in one
    /// direction jump thirty seconds from the fourth press and one minute
    /// from the eighth. A change of direction restores fine control.
    public mutating func move(
      _ input: Direction, from position: TimeInterval, in range: ClosedRange<TimeInterval>,
      paused: Bool, at now: ContinuousClock.Instant = .now
    ) -> TimeInterval? {
      let length = range.upperBound - range.lowerBound
      guard position.isFinite, length.isFinite, length > 0 else {
        reset()
        return nil
      }
      if let last, now >= last, last.duration(to: now) < .milliseconds(400), direction == input {
        repeats = min(7, repeats + 1)
      } else {
        repeats = 0
      }
      direction = input
      last = now
      let step: Double
      if accelerates && length >= 600 && repeats >= 7 {
        step = 60
      } else if accelerates && length >= 300 && repeats >= 3 {
        step = 30
      } else {
        step = Double(interval.rawValue)
      }
      let origin = min(range.upperBound, max(range.lowerBound, position))
      // At the exact end a paused seek can leave no picture on screen.
      let end = range.upperBound - (paused ? min(0.05, length / 10) : 0)
      let target = xvp_apple_v1_target(
        .offset, input == .backward ? -step : step, origin, range.lowerBound, end)
      return target.isFinite ? target : nil
    }
  }
#endif
