import Foundation
import Observation
import XVP

/// Moves through a film with the pointer or two fingers. The picture follows as fast as it
/// can, and playback goes on after that.
@Observable final class Scrubbing {
  /// Where the pointer is. Nil while nobody scrubs.
  private(set) var time: TimeInterval?
  var previous: TimeInterval?
  /// Whether the film plays again after that.
  private(set) var resumes = false
  /// Where the film was before, so that a hand finds the way back.
  private(set) var origin: TimeInterval?
  @ObservationIgnored private let player: Player
  @ObservationIgnored private var seeking: Task<Void, Never>?

  init(player: Player) { self.player = player }

  var isActive: Bool { time != nil }

  func toggleResume() { resumes.toggle() }

  func begin() {
    guard time == nil else { return }
    time = player.currentTime
    origin = time
    resumes = player.isPlaying
    if resumes { player.pause() }
  }

  /// How far it goes. At its very end a film is over, and the next one would start while
  /// somebody still drags.
  var limits: ClosedRange<TimeInterval>? {
    guard let range = player.timeline?.seekableRange else { return nil }
    let end = player.isLive ? range.upperBound : range.upperBound - 0.25
    return range.lowerBound...max(range.lowerBound, end)
  }

  func move(to target: TimeInterval) {
    guard target.isFinite, let limits else { return }
    let next = min(max(target, limits.lowerBound), limits.upperBound)
    // Two fingers can keep moving long after the picture reaches either end.
    guard next != time else { return }
    begin()
    time = next
    // One seek at a time. A new one for each move would show no picture before the end.
    guard seeking == nil else { return }
    seeking = Task {
      defer { if !Task.isCancelled { seeking = nil } }
      var last: TimeInterval?
      while !Task.isCancelled, let time, time != last {
        last = time
        // Keep the playhead live, but ask for at most 30 preview pictures a second.
        let nextPreview = ContinuousClock.now + .seconds(1.0 / 30)
        try? await player.seek(to: time)
        try? await Task.sleep(until: nextPreview, clock: .continuous)
      }
    }
  }

  func end(resuming: Bool = true) {
    guard let target = time else { return }
    if let origin, abs(target - origin) > 0.01 { previous = origin }
    let resumes = resumes && resuming
    let needsSeek = player.seekTarget != nil || player.currentTime != target
    cancel()
    if needsSeek { player.seek(to: target) }
    // Play would start a film over that is at its end.
    if resumes, player.status != .ended { player.play() }
  }

  /// Let go without a move. The time belongs to a film that is not there any more.
  func cancel() {
    seeking?.cancel()
    seeking = nil
    time = nil
    origin = nil
    resumes = false
  }
}

/// Integrate only sideways motion. Changing precision never changes the chosen time.
struct TimelineDrag {
  private var last: CGPoint?
  private var position: CGFloat = 0

  mutating func move(to point: CGPoint, width: CGFloat) -> CGFloat {
    let distance = max(0, abs(point.y - TimelineBar.height / 2) - 16)
    let scale = 1 + pow(distance / 48, 2)
    position = last.map { position + (point.x - $0.x) / scale } ?? point.x
    last = point
    return min(max(0, position), width)
  }
}

enum LoopEnd: CaseIterable {
  case start, end

  func time(in loop: ClosedRange<Double>) -> Double {
    self == .start ? loop.lowerBound : loop.upperBound
  }

  func moving(_ loop: ClosedRange<Double>, to time: Double, in range: ClosedRange<Double>)
    -> ClosedRange<Double>
  {
    guard time.isFinite, range.lowerBound <= loop.lowerBound, loop.upperBound <= range.upperBound,
      loop.upperBound - loop.lowerBound >= 0.1
    else { return loop }
    // Rounding down by a fraction of a second can make the player discard a short loop.
    switch self {
    case .start:
      return max(range.lowerBound, min(time, (loop.upperBound - 0.1).nextDown))...loop.upperBound
    case .end:
      return loop.lowerBound...min(range.upperBound, max(time, (loop.lowerBound + 0.1).nextUp))
    }
  }
}
