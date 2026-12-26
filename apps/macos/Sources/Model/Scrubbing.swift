import Foundation
import Observation
import XVP

/// Moves through a film with the pointer or two fingers. The picture follows as fast as it
/// can, and playback goes on after that.
@Observable final class Scrubbing {
  /// Where the pointer is. Nil while nobody scrubs.
  private(set) var time: TimeInterval?
  /// Whether the film plays again after that.
  private(set) var resumes = false
  /// Where the film was before, so that a hand finds the way back.
  private(set) var origin: TimeInterval?
  @ObservationIgnored private let player: Player
  @ObservationIgnored private var seeking: Task<Void, Never>?

  init(player: Player) { self.player = player }

  var isActive: Bool { time != nil }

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
    begin()
    time = min(max(target, limits.lowerBound), limits.upperBound)
    // One seek at a time. A new one for each move would show no picture before the end.
    guard seeking == nil else { return }
    seeking = Task {
      var last: TimeInterval?
      while let time, time != last {
        last = time
        try? await player.seek(to: time)
      }
      seeking = nil
    }
  }

  func end() {
    guard let target = time else { return }
    let resumes = resumes
    cancel()
    // The last seek may have gone somewhere before this.
    player.seek(to: target)
    // Play would start a film over that is at its end.
    if resumes, player.status != .ended { player.play() }
  }

  /// Let go without a move. The time belongs to a film that is not there any more.
  func cancel() {
    time = nil
    origin = nil
    resumes = false
  }
}
