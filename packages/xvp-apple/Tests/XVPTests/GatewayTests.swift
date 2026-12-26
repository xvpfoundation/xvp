#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import Testing
  import os

  @testable import XVP

  private let gatewayPort = ProcessInfo.processInfo.environment["XVP_GATEWAY_PORT"].flatMap(
    UInt16.init)
  private let transports: [XVPGatewayFeed.Transport] = [.rtsp, .rtp, .udpMulticast, .srt, .rist]

  extension CodecTests {
    @Test(.enabled(if: gatewayPort != nil), arguments: transports)
    func gatewayPlayback(_ transport: XVPGatewayFeed.Transport) async throws {
      let port = try #require(gatewayPort)
      try await checkGateway(transport, port: port)
    }

    #if os(tvOS)
      @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_RTC_PORT"] != nil))
      func gatewayPeerPlayback() async throws {
        let value = try #require(ProcessInfo.processInfo.environment["XVP_RTC_PORT"])
        try await checkGateway(.webRTC, port: #require(UInt16(value)))
      }
    #endif

    private func checkGateway(_ transport: XVPGatewayFeed.Transport, port: UInt16) async throws {
      let url = try #require(URL(string: "http://127.0.0.1:\(port)/\(transport.rawValue).ts"))
      let feed = try XVPGatewayFeed(id: "camera_3-w", transport: transport)
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      let probe = MatrixProbe()
      probe.observe(player)
      let released = OSAllocatedUnfairLock(initialState: 0)
      let start = ContinuousClock.now
      try await player.openGateway(feed) { requested in
        guard requested == feed else { throw XVPError.invalidSource }
        return XVPGatewayOutput(url: url) { released.withLock { $0 += 1 } }
      }
      let opening = start.duration(to: .now)
      #expect(player.isLive && player.state == .paused && player.usesSoftwareDecoding)
      let position = player.currentTime
      player.play()
      try await wait(player, timeout: .seconds(12)) {
        player.state == .playing && player.currentTime > position + 1.5
          && probe.videoSpan > 1.5 && probe.signalSeconds > 1.5
      }
      #expect(player.reconnectAttempts == 0)
      #expect(!probe.unreadable && probe.changed && probe.orderedStamps)
      let first = try #require(probe.firstVideo)
      let audio = try #require(probe.firstAudio)
      let stamp = try #require(probe.firstStamp)
      // Matching clocks alone did not catch a receiver losing its first GOP.
      #expect(stamp == 0)
      print(
        "XVP GATEWAY CLOCK \(transport.rawValue) video=\(first) audio=\(audio) gap=\(probe.maximumAudioGap) overlap=\(probe.maximumAudioOverlap)"
      )
      #expect(abs(first - audio - Double(stamp) / 4) < 0.1)
      #expect(probe.maximumAudioGap < 0.001 && probe.maximumAudioOverlap < 0.001)
      #expect(released.withLock { $0 } == 0)
      let report = try #require(player.playbackReport())
      #expect(!report.contains(feed.id) && !report.contains(url.host ?? ""))
      print(
        "XVP GATEWAY \(transport.rawValue) open=\(opening) position=\(player.currentTime) \(probe.summary)"
      )
      try await player.shutdown(timeout: .seconds(3))
      player.close()
      #expect(released.withLock { $0 } == 1)
    }

    @Test func gatewayRejectsUnsafeRoutes() async throws {
      for id in ["", "-abc", "rtsp://a", "a\0b", "café", String(repeating: "m", count: 129)] {
        #expect(throws: XVPError.invalidSource) { try XVPGatewayFeed(id: id, transport: .rtsp) }
      }
      let player = XVPPlayer()
      defer { player.close() }
      let feed = try XVPGatewayFeed(id: "a", transport: .rtp)
      let routes = [
        "file:///test.ts", "http://example.invalid/x.ts", "https://a@b/x.ts",
        "https://a/x.ts?token", "https://a/x.ts#chapter", "https://a/x.m3u8",
      ]
      for route in routes {
        let url = try #require(URL(string: route))
        let released = OSAllocatedUnfairLock(initialState: 0)
        await #expect(throws: XVPError.invalidSource) {
          try await player.openGateway(feed) { _ in
            XVPGatewayOutput(url: url) { released.withLock { $0 += 1 } }
          }
        }
        #expect(released.withLock { $0 } == 1 && player.state == .idle)
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_BROADCAST_PORT"] != nil))
    func gatewayRejectsRedirect() async throws {
      let port = try #require(
        ProcessInfo.processInfo.environment["XVP_BROADCAST_PORT"].flatMap(UInt16.init))
      let url = try #require(URL(string: "http://127.0.0.1:\(port)/redirect.ts"))
      let released = OSAllocatedUnfairLock(initialState: 0)
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let feed = try XVPGatewayFeed(id: "main", transport: .rtsp)
      await #expect(throws: XVPError.self) {
        try await player.openGateway(feed) { _ in
          XVPGatewayOutput(url: url) { released.withLock { $0 += 1 } }
        }
      }
      #expect(player.state == .failed && player.reconnectAttempts == 0)
      #expect(player.progress.videoFrames == 0 && released.withLock { $0 } == 1)
    }

    @Test func gatewayLateOutput() async throws {
      let player = XVPPlayer()
      defer { player.close() }
      let feed = try XVPGatewayFeed(id: "studio", transport: .srt)
      let url = try #require(URL(string: "https://example.invalid/channel.ts"))
      for timedOut in [false, true] {
        let released = OSAllocatedUnfairLock(initialState: 0)
        let gate = OSAllocatedUnfairLock<CheckedContinuation<Void, Never>?>(initialState: nil)
        let pending = Task {
          try await player.openGateway(feed, timeout: timedOut ? .milliseconds(200) : .seconds(10))
          { _ in
            await withCheckedContinuation { waiter in gate.withLock { $0 = waiter } }
            return XVPGatewayOutput(url: url) { released.withLock { $0 += 1 } }
          }
        }
        try await wait(player) { gate.withLock { $0 != nil } }
        if timedOut {
          await #expect(throws: XVPError.timedOut) { try await pending.value }
        } else {
          player.close()
          await #expect(throws: CancellationError.self) { try await pending.value }
        }
        gate.withLock { $0 }?.resume()
        try await wait(player) { released.withLock { $0 } == 1 }
        #expect(player.state == .idle && player.connection == nil)
      }
    }
  }
#endif
