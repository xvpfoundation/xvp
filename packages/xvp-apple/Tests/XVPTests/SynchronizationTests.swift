import Foundation
import Observation
import Testing

@testable import XVP

extension CodecTests {
  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func pauseDuringCorrection(_ decoding: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: decoding)
    let group = UUID()
    let follower = try player.follow(group: group)
    let leader = try player.lead(group: group)
    let packet = XVPSyncSample(
      group: group, sequence: 1, duration: try #require(player.duration),
      position: 2, rate: 1.5, playing: true)
    withObservationTracking {
      _ = player.requestedPosition
    } onChange: {
      Task { @MainActor in
        #expect(leader.sample() == nil)
        do {
          let overlap = try await follower.apply(packet, age: 0)
          #expect(overlap == nil)
        } catch {
          Issue.record(error)
        }
        player.pause()
      }
    }
    await #expect(throws: CancellationError.self) { try await follower.apply(packet, age: 0) }
    #expect(player.state == .paused && player.preferredRate == 1)
    #expect(player.requestedPosition == nil)
    #expect(player.syncFollower == nil)
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func synchronizedPlayback(_ decoding: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let a = XVPPlayer()
    let b = XVPPlayer()
    a.isMuted = true
    b.isMuted = true
    defer {
      a.close()
      b.close()
    }
    let group = UUID()
    #expect(throws: XVPError.seekUnavailable) { try b.follow(group: group) }
    try await a.open(clip, decoding: decoding == .native ? .software : .native)
    try await b.open(clip, decoding: decoding)
    let leader = try a.lead(group: group)
    let follower = try b.follow(group: group)
    let start = try #require(leader.sample())
    try await a.seek(to: 1.25)
    #expect(a.setRate(1.5))
    let sample = try #require(leader.sample())
    let wire = try JSONEncoder().encode(sample)
    let pause = try JSONDecoder().decode(XVPSyncSample.self, from: wire)
    #expect(!pause.playing && pause.rate == 1.5)
    let wrong = try #require(try a.lead(group: UUID()).sample())
    #expect(try await follower.apply(wrong, age: 0) == nil)
    for age in [Double.nan, -1, 2.001] {
      #expect(try await follower.apply(pause, age: age) == nil)
    }
    let drift = try #require(try await follower.apply(pause, age: 0.3))
    #expect(abs(drift - 1.25) < 0.02)
    #expect(abs(b.currentTime - pause.position) < 0.02)
    #expect(b.state == .paused && b.preferredRate == 1.5)
    #expect(try await follower.apply(start, age: 0) == nil)
    #expect(try await follower.apply(pause, age: 0) == nil)

    a.play()
    try await wait(a) { a.state == .playing && a.currentTime > 1.35 }
    let play = try #require(leader.sample())
    try await Task.sleep(for: .milliseconds(200))
    let delta = try #require(try await follower.apply(play, age: 0.2))
    #expect(abs(delta - (play.position + 0.3 - pause.position)) < 0.02)
    try await wait(b) { b.state == .playing && b.currentTime > play.position + 0.3 }
    #expect(b.playbackRate == 1.5)
    a.pause()
    try await a.seek(to: 0.5)
    let back = try #require(leader.sample())
    #expect(try await follower.apply(back, age: 0) != nil)
    #expect(b.state == .paused && abs(b.currentTime - 0.5) < 0.02)
    try await b.seek(to: 1)
    let later = try #require(leader.sample())
    #expect(try await follower.apply(later, age: 0) == nil)
    #expect(abs(b.currentTime - 1) < 0.02)
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func synchronizationOwnership(_ decoding: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: decoding)
    let group = UUID()
    let leader = try player.lead(group: group)
    let duration = try #require(player.duration)
    func message(_ length: Double, _ rate: Double = 1) -> XVPSyncSample {
      .init(
        group: group, sequence: 1, duration: length, position: duration - 0.1,
        rate: rate, playing: true)
    }
    let first = try player.follow(group: group)
    let next = try player.follow(group: group)
    let end = message(duration)
    first.stop()
    #expect(try await first.apply(end, age: 1) == nil)
    #expect(try await next.apply(message(duration + 1), age: 1) == nil)
    #expect(try await next.apply(message(duration, .nan), age: 1) == nil)
    let task = Task { try await next.apply(end, age: 1) }
    task.cancel()
    await #expect(throws: CancellationError.self) { try await task.value }
    #expect(try await next.apply(end, age: 1) != nil)
    #expect(player.state != .playing && player.currentTime >= duration - 0.05)
    let fresh = try player.follow(group: group)
    #expect(try await fresh.apply(end, age: 1) != nil)
    let pause = try #require(leader.sample())
    fresh.stop()
    #expect(try await fresh.apply(pause, age: 0) == nil)
    let interrupted = try player.follow(group: group)
    player.interruption(began: true, resume: false)
    #expect(try await interrupted.apply(end, age: 1) == nil)
    player.interruption(began: false, resume: false)
    let retired = try player.follow(group: group)
    try await player.open(clip, decoding: decoding)
    #expect(leader.sample() == nil)
    #expect(try await retired.apply(end, age: 1) == nil)
  }
}
