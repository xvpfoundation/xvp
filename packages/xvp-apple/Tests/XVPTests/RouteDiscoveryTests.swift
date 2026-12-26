import AVFoundation
import Testing

@testable import XVP

extension CodecTests {
  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_DISCOVERY"] == "1"))
  func routeDetection() async throws {
    let detector = AVRouteDetector()
    let clock = ContinuousClock.now
    defer { #expect(!detector.isRouteDetectionEnabled) }
    let available = try await XVPRoutePicker.detect(using: detector)
    print("XVP DETECTOR available=\(available) elapsed=\(clock.duration(to: .now))")
    #expect(!detector.isRouteDetectionEnabled)
    #expect(clock.duration(to: .now) < .seconds(4))
    let task = Task { try await XVPRoutePicker.detect(using: detector) }
    try await Task.sleep(for: .milliseconds(50))
    if !detector.multipleRoutesDetected && detector.isRouteDetectionEnabled {
      task.cancel()
      await #expect(throws: CancellationError.self) { try await task.value }
      print("XVP DETECTOR cancelled while enabled")
    } else {
      let found = try await task.value
      #expect(found)
      print("XVP DETECTOR early route=\(found)")
    }
  }

  @Test func receiverPolicy() async throws {
    typealias Receiver = XVPRemoteSession<Bool>
    var starts = 0
    var stops = 0
    func prepare(_ url: URL) throws -> Receiver {
      try Receiver(
        url: url,
        connect: { _ in
          starts += 1
          return true
        }, disconnect: { stops += 1 })
    }
    for invalid in [
      "http://example.org/a", "file:///tmp/a", "https://user@example.org/a",
      "https://example.org/a?token=hidden", "https://example.org/a#private",
      "https://example.org:0/a",
    ] {
      let url = try #require(URL(string: invalid))
      #expect(throws: Receiver.Failure.rejected) { try prepare(url) }
    }
    let url = try #require(URL(string: "https://example.org/movie.mp4"))
    let first = try prepare(url)
    first.stop()
    first.stop()
    await #expect(throws: Receiver.Failure.alreadyUsed) { try await first.start() }
    #expect(stops == 1 && starts == 0)
    let next = try prepare(url)
    let task = Task { try await next.start() }
    task.cancel()
    await #expect(throws: CancellationError.self) { try await task.value }
    #expect(stops == 2 && starts == 0)
    let failed = try Receiver(
      url: url, connect: { _ in throw Receiver.Failure.unavailable },
      disconnect: { stops += 1 })
    await #expect(throws: Receiver.Failure.unavailable) { try await failed.start() }
    #expect(stops == 3)
    for cancel in [true, false] {
      let before = stops
      var waiting: CheckedContinuation<Bool, Never>?
      let pending = try Receiver(
        url: url,
        connect: { _ in
          await withCheckedContinuation { waiting = $0 }
        },
        disconnect: {
          stops += 1
          waiting?.resume(returning: true)
          waiting = nil
        })
      let attempt = Task { try await pending.start() }
      let end = ContinuousClock.now + .seconds(1)
      while waiting == nil && ContinuousClock.now < end { await Task.yield() }
      try #require(waiting != nil)
      await #expect(throws: Receiver.Failure.alreadyUsed) { try await pending.start() }
      if cancel { attempt.cancel() } else { pending.stop() }
      await #expect(throws: CancellationError.self) { try await attempt.value }
      pending.stop()
      #expect(stops == before + 1 && waiting == nil)
    }
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func localReceiver(_ decoding: XVPPlayer.Decoding) async throws {
    let item = try #require(URL(string: "https://example.org/movie.mp4"))
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    var stops = 0
    let session = try XVPRemoteSession(
      url: item,
      connect: { url in
        try #require(url == item)
        try await player.open(clip, decoding: decoding)
        return player
      },
      disconnect: {
        player.close()
        stops += 1
      })
    defer { session.stop() }
    let controls = try await session.start()
    controls.play()
    try await wait(player) { player.state == .playing && player.currentTime > 0.2 }
    controls.pause()
    try await controls.seek(to: 1.5)
    #expect(player.state == .paused && abs(player.currentTime - 1.5) < 0.02)
    controls.play()
    try await wait(player) { player.state == .playing && player.currentTime > 1.7 }
    session.stop()
    session.stop()
    #expect(player.connection == nil && !player.wantsPlayback && stops == 1)
  }
}
