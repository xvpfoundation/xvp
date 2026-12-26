#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import Testing
  import VideoToolbox

  @testable import XVP

  private let chunkPort = ProcessInfo.processInfo.environment["XVP_CHUNK_PORT"].flatMap(UInt16.init)
  private struct ChunkHost {
    let base: URL
    var stream: URL { base.appending(path: "chunks.mpd") }
    init() throws {
      let port = try #require(chunkPort)
      base = try #require(URL(string: "http://127.0.0.1:\(port)"))
    }
    @discardableResult
    func control(_ name: String) async throws -> Int {
      var request = URLRequest(url: base.appending(path: name))
      request.httpMethod = "POST"
      request.setValue("chunks", forHTTPHeaderField: "X-XVP-Fixture")
      let (data, response) = try await URLSession.shared.data(for: request)
      try #require((response as? HTTPURLResponse)?.statusCode == 200)
      return try #require(Int(String(decoding: data, as: UTF8.self)))
    }
    func closed() async throws {
      let deadline = ContinuousClock.now + .seconds(2)
      while try await control("count") != 0 {
        guard ContinuousClock.now < deadline else { throw XVPError.timedOut }
        try await Task.sleep(for: .milliseconds(20))
      }
    }
  }

  extension CodecTests {
    @Test func rejectUnsafeDASHSamples() async throws {
      let valid = try #require(URL(string: "https://example.invalid/stream.mpd"))
      for source in [
        "file:///tmp/manifest.mpd", "http://example.invalid/example.mpd",
        "https://user@example.invalid/x.mpd", "https://example.invalid/x.mpd?query=.mpd",
        "https://example.invalid/foo.mpd#fragment.mpd", "https://example.invalid/x.m3u8",
        "https://example.invalid/encoded%2Empd", "https://example.mpd",
      ] {
        let url = try #require(URL(string: source))
        await #expect(throws: XVPError.invalidSource) { try await XVPMedia.probeDASHDecoding(url) }
      }
      var options = XVPOptions()
      options.headers = ["Authorization": "test"]
      await #expect(throws: XVPError.invalidSource) {
        try await XVPMedia.probeDASHDecoding(valid, options: options)
      }
      await #expect(throws: XVPError.invalidSource) {
        try await XVPMedia.consumeDASHSamples(valid, limit: 0) { _ in true }
      }
    }

    @Test(.enabled(if: chunkPort != nil), arguments: [false, true])
    func headlessDASH(hardware: Bool) async throws {
      let host = try ChunkHost()
      try await host.control("reset")
      try await host.closed()
      var options = XVPOptions()
      options.hardware = hardware
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 4000
      let info = try await XVPMedia.probeDASHDecoding(host.stream, options: options)
      try #require(info.media.live && info.media.dash != nil && !info.reachedEnd)
      try #require(info.videoFrames > 0 && info.audioBuffers > 0)
      #if targetEnvironment(simulator)
        // The simulator can lack the AVC device that the reader checks
        // before attempting VideoToolbox. Require the exact fallback path.
        let supported = VTIsHardwareDecodeSupported(kCMVideoCodecType_H264)
        print("XVP HEADLESS simulator requested=\(hardware) avcDevice=\(supported)")
        let expectVT = hardware && supported
      #else
        let expectVT = hardware
      #endif
      #expect(info.videoToolboxFrames == (expectVT ? info.videoFrames : 0))
      try await host.closed()
      let probe = MatrixProbe()
      let report = try await XVPMedia.consumeDASHSamples(host.stream, limit: 210, options: options)
      {
        (item: sending XVPDecodedSample) in
        if await probe.accept(item) {
          try #require(try await host.control("count") == 2)
          try await host.control("finish")
        }
        return true
      }
      try await host.closed()
      #expect(!report.reachedEnd && report.videoFrames + report.audioBuffers == 210)
      #expect(report.videoToolboxFrames == (expectVT ? report.videoFrames : 0))
      #expect(probe.usedVideoToolbox == expectVT)
      #expect(probe.videoSpan > 2.5 && probe.signalSeconds > 2.5 && probe.changed)
      #expect(probe.orderedStamps && probe.maximumAudioGap < 0.001 && !probe.unreadable)
      print(
        "XVP HEADLESS \(probe.summary) frames=\(report.videoFrames) audio=\(report.audioBuffers)")
    }

    @Test(.enabled(if: chunkPort != nil))
    func interruptHeadlessDASH() async throws {
      let host = try ChunkHost()
      try await host.control("reset")
      try await host.closed()
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 8000
      for action in ["cancel", "cut", "stop"] {
        let probe = MatrixProbe()
        let task = Task {
          try await XVPMedia.consumeDASHSamples(host.stream, limit: 210, options: options) {
            (item: sending XVPDecodedSample) in
            let ready = await probe.accept(item)
            return !(action == "stop" && ready)
          }
        }
        defer { task.cancel() }
        let deadline = ContinuousClock.now + .seconds(3)
        while probe.signalSeconds < 0.5 && ContinuousClock.now < deadline {
          try await Task.sleep(for: .milliseconds(10))
        }
        try #require(probe.signalSeconds >= 0.5)
        if action == "stop" {
          let result = try await task.value
          #expect(!result.reachedEnd && result.videoFrames + result.audioBuffers < 210)
        } else {
          try #require(try await host.control("count") == 2)
          if action == "cancel" {
            task.cancel()
            await #expect(throws: CancellationError.self) { try await task.value }
          } else {
            try await host.control("cut")
            do {
              _ = try await task.value
              Issue.record("The headless reader accepted a truncated response")
            } catch XVPError.playbackFailed {
              // No automatic reconnect or second source in a headless scan.
            }
          }
        }
        try await host.closed()
      }
    }

    #if os(macOS) || (os(tvOS) && targetEnvironment(simulator))
      @Test(.enabled(if: chunkPort != nil))
      func reportHeldDASH() async throws {
        let host = try ChunkHost()
        try await host.control("reset")
        try await host.closed()
        let player = XVPPlayer()
        player.isMuted = true
        defer { player.close() }
        var options = XVPOptions()
        options.hardware = false
        options.dashJoinDelay = 4
        options.requestTimeoutMs = 8000
        try await player.open(host.stream, options: options)
        let stream = player.events()
        var observations: [(XVPPlayer.State, Double)] = []
        let observer = Task {
          for await event in stream {
            if case .state(let state) = event.kind {
              observations.append((state, ProcessInfo.processInfo.systemUptime))
            }
          }
        }
        defer { observer.cancel() }
        player.play()
        try await wait(player) { player.currentTime > 0.55 && player.state == .playing }
        let before = try ExportCheck(player)
        try #require(before.stalls == 0 && before.duration == 0)
        try await wait(player) { player.state == .buffering && observations.last?.0 == .buffering }
        let stalled = try #require(observations.last?.1)
        let time = player.currentTime
        try #require(try await host.control("count") == 2)
        try await Task.sleep(for: .milliseconds(450))
        let during = try ExportCheck(player)
        #expect(during.stalls == 1 && during.duration >= 400)
        #expect(abs(player.currentTime - time) < 0.02)
        try await host.control("finish")
        try await wait(player) { player.currentTime > 2.45 && observations.last?.0 == .playing }
        let resumed = try #require(observations.first { $0.0 == .playing && $0.1 > stalled })
        let elapsed = Int(((resumed.1 - stalled) * 1000).rounded())
        player.pause()
        let after = try ExportCheck(player)
        #expect(after.stalls == 1 && after.duration >= during.duration)
        #expect(abs(after.duration - elapsed) < 50)
        let start = try #require(after.events.last { $0.1 == "buffering" })
        let end = try #require(after.events.last { $0.1 == "playing" })
        #expect(end.0 - start.0 == after.duration)
        print("XVP REPORT elapsed=\(elapsed) during=\(during.duration) after=\(after.duration)")
        try await Task.sleep(for: .milliseconds(100))
        let paused = try ExportCheck(player)
        #expect(paused.duration == after.duration)
        try await player.shutdown(timeout: .seconds(2))
        #expect(player.playbackReport() == nil)
        try await host.closed()
      }
    #endif

    @Test(.enabled(if: chunkPort != nil))
    func replaceEarlyDASH() async throws {
      let host = try ChunkHost()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await host.control("reset")
      try await host.closed()
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 8000
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      for position in [0.0, 0.55, 1.95] {
        let moving = position > 0
        // The first fragment has only 1.92 s of audio. The extended
        // response must cross 1.95 s while the third header is incomplete.
        let extended = position == 1.95
        options.dashJoinDelay = extended ? 6 : 4
        let url = extended ? host.base.appending(path: "two/chunks.mpd") : host.stream
        try await player.open(url, autoplay: moving, options: options)
        if moving {
          do { try await wait(player) { player.currentTime > position } } catch {
            print(
              "XVP CHUNK waiting=\(position) reached=\(player.currentTime) video=\(player.progress.videoFrames) audio=\(player.progress.audioBuffers) state=\(player.state)"
            )
            throw error
          }
        }
        try #require(try await host.control("count") == 2)
        try await player.open(clip, decoding: .software)
        try await host.closed()
        #expect(!player.isLive && player.state == .paused && player.reconnectAttempts == 0)
      }
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: chunkPort != nil))
    func earlyDASHStarvation() async throws {
      let host = try ChunkHost()
      try await host.control("reset")
      try await host.closed()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 8000
      try await player.open(host.stream, autoplay: true, options: options)
      // Reproduce the original seven-second window with both tails held.
      // Playing through this gap without media would be a clock failure.
      let end = ContinuousClock.now + .seconds(7)
      try await wait(player) { player.state == .playing && player.currentTime > 0.55 }
      while ContinuousClock.now < end {
        try #require(player.currentTime < 1.95 && player.reconnectAttempts == 0)
        try await Task.sleep(for: .milliseconds(50))
      }
      try #require(player.state == .buffering && player.currentTime < 1.95)
      try #require(try await host.control("count") == 2)
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(clip, decoding: .software)
      try await host.closed()
      #expect(!player.isLive && player.state == .paused && player.reconnectAttempts == 0)
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: chunkPort != nil), arguments: [false, true])
    func replacePublishedDASH(starved: Bool) async throws {
      let host = try ChunkHost()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await host.control("reset")
      try await host.closed()
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 8000
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(host.stream, autoplay: true, options: options)
      try await wait(player) { player.currentTime > 0.55 }
      if starved {
        try await wait(player) { player.state == .buffering }
        #expect(player.currentTime < 1.95)
      } else {
        try await host.control("more")
        try await wait(player) { player.currentTime > 1.95 }
      }
      try #require(try await host.control("count") == 2)
      let position = player.currentTime
      let start = ProcessInfo.processInfo.systemUptime
      try await player.open(clip, decoding: .software)
      try await host.closed()
      let elapsed = ProcessInfo.processInfo.systemUptime - start
      print("XVP CHUNK starved=\(starved) replacedAt=\(position) closedSeconds=\(elapsed)")
      #expect(
        elapsed <= 2 && !player.isLive && player.state == .paused && player.reconnectAttempts == 0)
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: chunkPort != nil))
    func cancelBlockedDASH() async throws {
      let host = try ChunkHost()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await host.control("reset")
      try await host.closed()
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 8000
      try await player.open(host.stream, autoplay: true, options: options)
      try await wait(player) { player.currentTime > 0.55 }
      try await Task.sleep(for: .seconds(2))
      try #require(try await host.control("count") == 2)
      let start = ProcessInfo.processInfo.systemUptime
      let position = player.currentTime
      try await player.shutdown(timeout: .seconds(2))
      try await host.closed()
      let elapsed = ProcessInfo.processInfo.systemUptime - start
      print("XVP CHUNK stoppedAt=\(position) closedSeconds=\(elapsed)")
      #expect(elapsed <= 2 && player.state == .idle)
    }

    @Test(.enabled(if: chunkPort != nil), arguments: [false, true])
    func truncatedEarlyDASH(last: Bool) async throws {
      let host = try ChunkHost()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await host.control("reset")
      try await host.closed()
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 8000
      try await player.open(host.stream, autoplay: true, options: options)
      try await wait(player) { player.currentTime > 0.55 }
      let original = try #require(player.connection)
      try #require(try await host.control("count") == 2)
      try await host.control(last ? "cut-last" : "cut")
      let start = ProcessInfo.processInfo.systemUptime
      try await host.closed()
      let elapsed = ProcessInfo.processInfo.systemUptime - start
      try await wait(player) {
        player.connection != original && player.currentTime > 0.4 && player.state == .playing
      }
      #expect(player.reconnectAttempts == 1)
      #if os(macOS) || (os(tvOS) && targetEnvironment(simulator))
        let report = try ExportCheck(player)
        #expect(report.events.filter { $0.1 == "reconnecting" }.count == player.reconnectAttempts)
        #expect(report.stalls == 1 && report.duration > 0)
        #expect(report.events.last?.1 == "playing")
      #endif
      try #require(try await host.control("count") == 2)
      print(
        "XVP CHUNK last=\(last) siblingClosedSeconds=\(elapsed) attempts=\(player.reconnectAttempts)"
      )
      try await host.control("finish")
      try await wait(player) { player.currentTime > 2.35 }
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: chunkPort != nil))
    func earlyDASHPlayback() async throws {
      let host = try ChunkHost()
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      try await host.control("reset")
      try await host.closed()
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 4
      options.requestTimeoutMs = 4000
      let probe = MatrixProbe()
      probe.observe(player)
      let start = ProcessInfo.processInfo.systemUptime
      try await player.open(host.stream, options: options)
      try #require(player.isLive && player.state == .paused)
      try #require(try await host.control("count") == 2)
      let original = player.connection
      player.play()
      try await wait(player, timeout: .seconds(3)) {
        player.currentTime > 0.55 && probe.signalSeconds > 0.5 && probe.changed
      }
      let elapsed = ProcessInfo.processInfo.systemUptime - start
      print("XVP CHUNK elapsed=\(elapsed) position=\(player.currentTime) \(probe.summary)")
      try #require(try await host.control("count") == 2)
      try await host.control("finish")
      try await wait(player) {
        player.currentTime > 2.35 && probe.videoSpan > 2.3 && probe.signalSeconds > 2.3
      }
      try await host.closed()
      #expect(original == player.connection && player.reconnectAttempts == 0)
      #expect(probe.orderedStamps && probe.maximumAudioGap < 0.001)
      print("XVP CHUNK finished position=\(player.currentTime) \(probe.summary)")
      try await player.shutdown(timeout: .seconds(2))
    }
  }
#endif
