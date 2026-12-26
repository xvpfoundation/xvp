import Foundation
import Testing

@testable import XVP

/// Whoever goes back from the end goes on watching, whatever plays the film.
@Suite(.serialized, .timeLimit(.minutes(2))) @MainActor struct EndTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private func wait(
    _ player: Player, _ reason: String, until isTrue: () -> Bool
  ) async throws {
    let deadline = ContinuousClock.now + .seconds(10)
    while !isTrue() {
      if case .failed(let error) = player.status { throw error }
      guard ContinuousClock.now < deadline else {
        throw Stalled(description: "\(reason): \(player.status) at \(player.currentTime)")
      }
      try await Task.sleep(for: .milliseconds(5))
    }
  }

  /// Play the last moments of the clip.
  private func open(_ player: Player, _ route: PlaybackRoute, before: Double) async throws {
    let film = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    var options = PlaybackOptions()
    options.route = route
    player.isMuted = true
    try await player.open(film, options: options)
    try await player.seek(to: try #require(player.duration) - before)
    player.play()
  }

  /// Go somewhere without waiting for it.
  private func leave(_ player: Player, for time: TimeInterval) { player.seek(to: time) }

  @Test(arguments: [PlaybackRoute.engine, .reader, .system])
  func whoeverGoesBackFromTheEndGoesOnWatching(_ route: PlaybackRoute) async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(player, route, before: 0.3)
    try await wait(player, "ends") { player.status == .ended && !player.isPlaying }
    leave(player, for: 0.5)
    #expect(player.isPlaying)
    try await wait(player, "goes on") { player.status == .playing && player.currentTime > 0.8 }
    #expect(player.isPlaying && player.currentTime < 2)
    // Who has paused there stays paused.
    try await player.seek(to: try #require(player.duration) - 0.3)
    try await wait(player, "ends again") { player.status == .ended && !player.isPlaying }
    player.pause()
    try await player.seek(to: 0.5)
    try await Task.sleep(for: .milliseconds(300))
    #expect(!player.isPlaying && player.status == .paused)
    #expect(abs(player.currentTime - 0.5) < 0.1)
  }

  @Test func playAfterASeekFromTheEndBeginsThere() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(player, .engine, before: 0.3)
    try await wait(player, "ends") { player.status == .ended }
    leave(player, for: 2)
    player.play()
    try await wait(player, "goes on") { player.status == .playing && player.seekTarget == nil }
    #expect(player.currentTime >= 1.95)
  }

  /// The word about the end can be on its way while somebody leaves.
  @Test func anEndFromBeforeASeekDoesNotCount() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(player, .engine, before: 1)
    try await wait(player, "plays") { player.status == .playing }
    let route = try #require(player.route as? EngineRoute)
    let seek = Task { try await player.seek(to: 0.5) }
    while player.seekTarget == nil { await Task.yield() }
    route.receive(.news(.status(.ended)))
    #expect(player.isPlaying && player.status != .ended)
    // Then comes what the seek did.
    route.receive(.news(.status(.buffering)))
    try await seek.value
    try await wait(player, "goes on") { player.currentTime > 0.8 }
    #expect(player.isPlaying && player.status != .ended)
    // The end itself is another matter.
    try await player.seek(to: try #require(player.duration))
    #expect(player.status == .ended && !player.isPlaying)
  }

  @Test func whoeverGoesBackInTheMomentOfTheEndGoesOnWatching() async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    try await open(player, .engine, before: 0.3)
    let duration = try #require(player.duration)
    for round in 0..<10 {
      try await player.seek(to: duration - 0.1)
      while player.status != .ended, player.currentTime < duration - 0.001 { await Task.yield() }
      try await Task.sleep(for: .microseconds(300 * round))
      try await player.seek(to: 0.5)
      try await wait(player, "goes on in round \(round)") {
        player.status == .playing && player.currentTime > 0.55
      }
      #expect(player.isPlaying)
    }
  }
}
