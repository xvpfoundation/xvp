import Testing

@testable import XVP

/// What counts as waiting and as playing.
struct ViewingTests {
  private let start = ContinuousClock.now

  private func at(_ seconds: Double) -> ContinuousClock.Instant { start + .seconds(seconds) }

  @Test func theWishToPlayStartsTheClock() {
    var viewing = Viewing()
    viewing.hear(.loading, at: at(0))
    viewing.hear(.paused, at: at(1))
    #expect(viewing.startDelay == nil)
    viewing.wish(at: at(5))
    viewing.hear(.buffering, at: at(5.1))
    // Whoever changes their mind did not wait for all of it.
    viewing.hear(.paused, at: at(6))
    viewing.wish(at: at(8))
    viewing.hear(.playing, at: at(8.5))
    #expect(viewing.startDelay == .seconds(0.5))
    viewing.hear(.paused, at: at(9))
    viewing.wish(at: at(20))
    viewing.hear(.playing, at: at(21))
    #expect(viewing.startDelay == .seconds(0.5))
  }

  @Test func onlyWhatPlaysCounts() {
    var viewing = Viewing()
    viewing.wish(at: at(0))
    viewing.hear(.playing, at: at(1))
    #expect(viewing.played(at: at(3)) == .seconds(2))
    viewing.hear(.buffering, at: at(4))
    #expect(viewing.played(at: at(9)) == .seconds(3))
    viewing.hear(.playing, at: at(10))
    viewing.hear(.paused, at: at(12))
    viewing.hear(.ended, at: at(13))
    #expect(viewing.played(at: at(99)) == .seconds(5))
  }

  @Test func eachAttemptToConnectCountsOnce() {
    var viewing = Viewing()
    viewing.hear(.playing, at: at(0))
    viewing.hear(.reconnecting(attempt: 1), at: at(1))
    viewing.hear(.reconnecting(attempt: 1), at: at(2))
    viewing.hear(.reconnecting(attempt: 2), at: at(3))
    #expect(viewing.reconnects == 2)
    viewing.hear(.playing, at: at(4))
    viewing.hear(.reconnecting(attempt: 1), at: at(5))
    #expect(viewing.reconnects == 3)
  }
}
