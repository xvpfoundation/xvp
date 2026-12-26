#if (DEBUG && os(macOS)) || targetEnvironment(simulator)
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(arguments: [false, true], [0.0, 2.5])
    func pauseDuringSeekStorm(native: Bool, target: Double) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(clip, autoplay: true, decoding: native ? .native : .software)
      try await wait(player) { player.currentTime > 0.1 }
      if native {
        let item = try #require(player.output.currentItem)
        NotificationCenter.default.post(
          name: AVPlayerItem.failedToPlayToEndTimeNotification, object: item,
          userInfo: [
            AVPlayerItemFailedToPlayToEndTimeErrorKey: NSError(
              domain: NSURLErrorDomain, code: NSURLErrorNetworkConnectionLost)
          ])
      } else {
        let output = try #require(player.software)
        let id = try #require(player.connection)
        player.sampleFailed(503, output: output, connection: id)
      }
      try await wait(player) { player.connection == nil && player.state == .reconnecting }
      for i in 0..<100 {
        try await player.seek(toFraction: Double((i * 37) % 101) / 100)
      }
      try await player.seek(to: target)
      await #expect(throws: XVPError.seekUnavailable) { try await player.seek(toFraction: 2) }
      player.pause()
      try #require(player.requestedPosition == target && player.state == .paused)
      try #require(player.reconnectAttempts == 0 && player.connection == nil)
      let events = player.events()
      player.play()
      try await wait(player) {
        player.requestedPosition == nil && player.state == .playing && player.currentTime > target
      }
      #expect(player.reconnectAttempts == 1)
      try await player.shutdown(timeout: .seconds(3))
      var landings = 0
      for await event in events {
        if case .seeked(let requested, let landed) = event.kind {
          #expect(requested == target && abs(landed - target) < 0.1)
          landings += 1
        }
        if case .finished = event.kind { break }
      }
      #expect(landings == 1)
    }

    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"),
      arguments: [false, true], [false, true])
    func seekDuringReaderLoss(native: Bool, playing: Bool) async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      let url = try labURL("/media/mp4-h264-aac.mp4")
      try await player.open(url, autoplay: playing, decoding: native ? .native : .software)
      if playing { try await wait(player) { player.currentTime > 0.1 } }
      let id = try #require(player.connection)
      let item = player.output.currentItem
      let oldOutput = player.software
      func loseNetwork() throws {
        if native {
          let retiredItem = try #require(item)
          let failure = NSError(domain: NSURLErrorDomain, code: NSURLErrorNetworkConnectionLost)
          NotificationCenter.default.post(
            name: AVPlayerItem.failedToPlayToEndTimeNotification, object: retiredItem,
            userInfo: [AVPlayerItemFailedToPlayToEndTimeErrorKey: failure])
        } else {
          player.sampleFailed(503, output: try #require(oldOutput), connection: id)
        }
      }
      try loseNetwork()
      try await wait(player) { player.connection == nil }
      try #require(player.state == (playing ? .reconnecting : .paused))
      try #require(player.media == nil)
      try await player.seek(to: 1.5)
      try await player.skip(0.75)
      #expect(player.requestedPosition == 2.25)
      try await player.seek(to: 3.25)
      #expect(player.requestedPosition == 3.25)
      #expect(player.connection == nil && player.reconnectAttempts == 0)
      #expect(player.wantsPlayback == playing)
      let probe = MatrixProbe()
      probe.observe(player)
      if !playing { player.play() }
      try await wait(player) {
        player.requestedPosition == nil && player.currentTime > 3.3 && player.state == .playing
      }
      try loseNetwork()  // A retired connection cannot charge another retry.
      try await wait(player) { player.currentTime > 3.5 }
      #expect(player.connection != id && player.reconnectAttempts == 1)
      if native {
        #expect(player.output.currentItem !== item)
        #expect(player.output.currentTime().seconds > 3.25)
      } else {
        try #require(probe.firstStamp == 13)
        let first = try #require(probe.firstVideo)
        #expect(abs(first - 3.25) < 0.05)
        #expect(probe.pcmSeconds > 0 && probe.peak > 32)
      }
      try await player.shutdown(timeout: .seconds(3))
      #expect(player.requestedPosition == nil && player.seekableRange == nil)
    }
  }
#endif
