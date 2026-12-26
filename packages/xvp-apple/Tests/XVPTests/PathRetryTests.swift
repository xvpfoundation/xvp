#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"),
      arguments: [false, true])
    func recoverPathAfterSeek(native: Bool) async throws {
      let player = XVPPlayer()
      #expect(!player.waitsForNetworkRecovery)
      player.waitsForNetworkRecovery = true
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      let url = try labURL("/media/mp4-h264-aac.mp4")
      try await player.open(url, autoplay: true, decoding: native ? .native : .software)
      try await wait(player) { player.currentTime > 0.1 }
      let old = try #require(player.connection)
      if native {
        let item = try #require(player.output.currentItem)
        let failure = NSError(domain: NSURLErrorDomain, code: NSURLErrorNetworkConnectionLost)
        NotificationCenter.default.post(
          name: AVPlayerItem.failedToPlayToEndTimeNotification, object: item,
          userInfo: [AVPlayerItemFailedToPlayToEndTimeErrorKey: failure])
      } else {
        player.sampleFailed(503, output: try #require(player.software), connection: old)
      }
      try await wait(player) { player.pathRetry != nil }
      let pending = try #require(player.pathRetry)
      pending.testUnavailable = true
      try await player.seek(to: 1.25)
      try await player.seek(to: 3.25)
      try await Task.sleep(for: .milliseconds(1300))
      try #require(
        pending.receivedPath && player.connection == nil && player.reconnectAttempts == 0)
      #expect(player.state == .reconnecting && player.wantsPlayback)
      let probe = MatrixProbe()
      probe.observe(player)
      let start = ProcessInfo.processInfo.systemUptime
      pending.testUnavailable = false
      pending.testUnavailable = true
      pending.testUnavailable = false
      try await wait(player) { player.currentTime > 3.4 && player.state == .playing }
      let elapsed = ProcessInfo.processInfo.systemUptime - start
      #expect(player.connection != old && player.reconnectAttempts == 1 && player.pathRetry == nil)
      #expect(player.requestedPosition == nil)
      if native {
        #expect(player.output.currentTime().seconds > 3.25)
      } else {
        #expect(probe.firstStamp == 13 && probe.signalSeconds > 0)
      }
      print(
        "XVP PATH native=\(native) resumedSeconds=\(elapsed) attempts=\(player.reconnectAttempts)")
      try await player.shutdown(timeout: .seconds(3))
    }

    @Test func boundedPathWait() async throws {
      let start = ProcessInfo.processInfo.systemUptime
      var attempts = 0
      let pending = PathRetry(delay: 100) { attempts += 1 }
      pending.testUnavailable = true
      try await Task.sleep(for: .milliseconds(510))
      #expect(attempts == 0)
      pending.testUnavailable = true
      while attempts == 0 && ProcessInfo.processInfo.systemUptime - start < 7 {
        try await Task.sleep(for: .milliseconds(20))
      }
      let elapsed = ProcessInfo.processInfo.systemUptime - start
      pending.testUnavailable = false
      #expect(attempts == 1 && elapsed >= 5.1 && elapsed < 7)
      print("XVP PATH limitSeconds=\(elapsed)")
    }
  }
#endif
