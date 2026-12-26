/// What a viewer gets to see of a source, for the statistics.
struct Viewing {
  /// From the wish to play until it plays.
  private(set) var startDelay: Duration?
  private(set) var reconnects = 0

  private var wished: ContinuousClock.Instant?
  private var hasPlayed: Duration = .zero
  /// Since when it plays without a pause.
  private var plays: ContinuousClock.Instant?
  private var attempt = 0

  /// The viewer wants to play only now, so nobody has waited before.
  mutating func wish(at now: ContinuousClock.Instant = .now) {
    if startDelay == nil { wished = now }
  }

  mutating func hear(_ status: PlaybackStatus, at now: ContinuousClock.Instant = .now) {
    if let plays { hasPlayed += now - plays }
    plays = status == .playing ? now : nil
    if status == .playing, startDelay == nil, let wished { startDelay = now - wished }
    var attempt = 0
    if case .reconnecting(let number) = status { attempt = number }
    // The same attempt can come again.
    if attempt != 0, attempt != self.attempt { reconnects += 1 }
    self.attempt = attempt
  }

  /// For how long it has played.
  func played(at now: ContinuousClock.Instant = .now) -> Duration {
    hasPlayed + (plays.map { now - $0 } ?? .zero)
  }
}
