#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import Testing

  @testable import XVP

  private let port = ProcessInfo.processInfo.environment["XVP_BROADCAST_PORT"]
  private func broadcast(_ name: String) throws -> URL {
    let n = try #require(port.flatMap(UInt16.init))
    return try #require(URL(string: "http://127.0.0.1:\(n)/\(name).ts"))
  }

  extension CodecTests {
    @Test(.enabled(if: port != nil))
    func transportReplay() async throws {
      let live = XVPPlayer()
      let replay = XVPPlayer()
      live.isMuted = true
      replay.isMuted = true
      defer {
        live.close()
        replay.close()
        SoftwareOutput.observeSubmission = nil
      }
      for small in [false, true] {
        var options = XVPOptions()
        options.mode = .live
        options.replayBytes = small ? 400 * 1024 : 1 << 20
        try await live.open(broadcast("ok"), autoplay: true, options: options)
        try await wait(live) { live.currentTime > 2.45 && live.progress.videoFrames > 56 }
        let source = try #require(await live.replaySnapshot())
        #expect(source.length <= UInt64(options.replayBytes))
        #expect(live.state == .playing && live.isLive)
        let probe = MatrixProbe()
        probe.observe(replay)
        try await replay.open(source, autoplay: true)
        try await wait(replay) { probe.videoSpan > 0.3 && probe.signalSeconds > 0.2 }
        #expect(live.wantsPlayback && live.currentTime > 2.65)
        live.close()
        #expect(await live.replaySnapshot() == nil)
        try await wait(replay) { replay.state == .ended }
        print(
          "XVP REPLAY small=\(small) bytes=\(source.length) frames=\(replay.progress.videoFrames) \(probe.summary)"
        )
        #expect(!replay.isLive && replay.seekableRange != nil)
        #expect(probe.firstStamp == (small ? 8 : 0) && probe.maxStamp == 15)
        #expect(replay.progress.videoFrames == (small ? 48 : 96))
        #expect(probe.orderedStamps && probe.changed && probe.signalSeconds > (small ? 1.5 : 3.5))
        let seek = MatrixProbe()
        seek.observe(replay)
        try await replay.seek(to: small ? 1.2 : 3.2)
        try await wait(replay) { seek.firstStamp != nil }
        #expect(seek.firstStamp == 12 && replay.state == .paused)
        replay.close()
      }
    }

    @Test(.enabled(if: port != nil))
    func transportReplayLimits() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.mode = .live
      for limit in [-1, 262143, 8_388_609] {
        options.replayBytes = limit
        await #expect(throws: XVPError.self) {
          try await player.open(broadcast("ok"), options: options)
        }
        #expect(await player.replaySnapshot() == nil)
      }
      options.replayBytes = 1 << 20
      try await player.open(broadcast("stalled"), options: options)
      #expect(await player.replaySnapshot() == nil)
      player.close()
      options.replayBytes = 0
      try await player.open(broadcast("ok"), options: options)
      #expect(await player.replaySnapshot() == nil)
    }

    @Test(.enabled(if: port != nil))
    func alternateStarts() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      let probe = MatrixProbe()
      probe.observe(player)
      let task = Task {
        try await player.openLive(
          broadcast("busy"), alternatives: [broadcast("down"), broadcast("ok")], autoplay: true)
      }
      try await wait(player) { player.state == .reconnecting }
      #expect(player.endpointIndex == 0 && player.wantsPlayback)
      player.pause()
      try await task.value
      #expect(player.endpointIndex == 2 && player.reconnectAttempts == 2)
      #expect(player.state == .paused && !player.wantsPlayback)
      player.play()
      try await wait(player) {
        player.state == .playing && probe.videoSpan > 0.6 && probe.signalSeconds > 0.6
      }
      #expect(probe.changed && probe.orderedStamps)
      print(
        "XVP BACKUP endpoint=\(player.endpointIndex) attempts=\(player.reconnectAttempts) \(probe.summary)"
      )
      player.close()
      #expect(player.endpointIndex == 0)
    }

    @Test(.enabled(if: port != nil))
    func alternateStall() async throws {
      try await stallRecovery(waitForPath: false)
    }

    @Test(.enabled(if: port != nil))
    func alternatePathWait() async throws {
      try await stallRecovery(waitForPath: true)
    }

    private func stallRecovery(waitForPath: Bool) async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      var options = XVPOptions()
      player.waitsForNetworkRecovery = waitForPath
      options.requestTimeoutMs = 15000
      try await player.openLive(
        broadcast("stalled"), alternatives: [broadcast("ok")], autoplay: true, options: options)
      try await wait(player) {
        player.progress.videoFrames > 10 && player.progress.audioBuffers > 10
      }
      #expect(player.endpointIndex == 0)
      let original = player.connection
      if waitForPath {
        try await wait(player, timeout: .seconds(18)) { player.pathRetry != nil }
        let pending = try #require(player.pathRetry)
        pending.testUnavailable = true
        try await Task.sleep(for: .milliseconds(1300))
        #expect(pending.receivedPath && player.endpointIndex == 0 && player.reconnectAttempts == 0)
        pending.testUnavailable = false
      }
      try await wait(player, timeout: .seconds(18)) { player.endpointIndex == 1 }
      let probe = MatrixProbe()
      probe.observe(player)
      try await wait(player) {
        player.state == .playing && probe.videoSpan > 0.6 && probe.signalSeconds > 0.6
      }
      #expect(player.reconnectAttempts == 1 && player.connection != original && player.isLive)
      #expect(probe.changed && probe.orderedStamps)
      print("XVP BACKUP recovered endpoint=\(player.endpointIndex) \(probe.summary)")
      try await player.shutdown(timeout: .seconds(17))
    }

    @Test(.enabled(if: port != nil))
    func alternateIsolation() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let ok = try broadcast("ok")
      let busy = try broadcast("busy")
      for name in ["denied", "later", "redirect"] {
        await #expect(throws: XVPError.self) {
          try await player.openLive(broadcast(name), alternatives: [ok])
        }
        #expect(player.endpointIndex == 0 && player.reconnectAttempts == 0)
      }
      for list in [
        [], [busy], [ok, ok], [ok, try broadcast("alt"), try broadcast("more")],
        [try #require(URL(string: ok.absoluteString + "?secret=1"))],
      ] {
        await #expect(throws: XVPError.invalidSource) {
          try await player.openLive(busy, alternatives: list)
        }
      }
      // Invalid arguments leave the previous transport error intact.
      // Reset before the asynchronous wait starts polling for errors.
      #expect(player.error == .playbackFailed(code: -1))
      player.close()
      let pending = Task { try await player.openLive(busy, alternatives: [ok]) }
      try await wait(player) { player.state == .reconnecting }
      pending.cancel()
      await #expect(throws: CancellationError.self) { try await pending.value }
      #expect(player.state == .idle)
      for monitor in [false, true] {
        player.waitsForNetworkRecovery = monitor
        let replace = Task { try await player.openLive(busy, alternatives: [ok]) }
        try await wait(player) { player.state == .reconnecting }
        let old = player.pathRetry
        #expect((old != nil) == monitor)
        old?.testUnavailable = true
        let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
        try await player.open(clip, decoding: .software)
        await #expect(throws: CancellationError.self) { try await replace.value }
        old?.testUnavailable = false
        #expect(player.pathRetry == nil && player.reconnectAttempts == 0)
        try await Task.sleep(for: .milliseconds(1100))
        #expect(player.state == .paused && !player.isLive && player.endpointIndex == 0)
      }
    }
  }
#endif
