#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import Testing

  @testable import XVP

  private let environment = ProcessInfo.processInfo.environment
  private let enabled = environment["XVP_PRIMARY_PORT"] != nil

  private struct Outage {
    let source: URL
    let mirror: URL
    let base: URL
    var options: XVPOptions {
      var settings = XVPOptions()
      settings.adaptiveMirrorOrigin = mirror
      return settings
    }
    init() throws {
      let a = try #require(environment["XVP_PRIMARY_PORT"].flatMap(UInt16.init))
      let b = try #require(environment["XVP_MIRROR_PORT"].flatMap(UInt16.init))
      source = try #require(URL(string: "http://127.0.0.1:\(a)"))
      mirror = try #require(URL(string: "http://127.0.0.1:\(b)"))
      base = source.appending(path: UUID().uuidString)
    }

    func stream(_ mode: String) -> URL {
      base.appending(path: mode).appending(path: "stream.mpd")
    }

    func counts() async throws -> [String: Int] {
      let session = URLSession(configuration: .ephemeral)
      defer { session.invalidateAndCancel() }
      let (data, _) = try await session.data(from: base.appending(path: "fixture/stats"))
      return try JSONDecoder().decode([String: Int].self, from: data)
    }
  }

  extension CodecTests {
    @Test(.enabled(if: enabled))
    func mirrorOutage() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      for mode in ["plain", "ranges"] {
        let trial = try Outage()
        let probe = MatrixProbe()
        probe.observe(player)
        try await player.open(trial.stream(mode), autoplay: true, options: trial.options)
        let connection = player.connection
        try await wait(player, timeout: .seconds(12)) { player.state == .ended }
        let counts = try await trial.counts()
        let dash = try #require(player.media?.dash)
        print(
          "XVP MIRROR \(mode) \(counts) reported=\(dash.mirroredResources ?? -1) \(probe.summary)")
        #expect(counts == ["invalid": 0, "primary": 2, "denied": 7, "mirror": 7])
        #expect(connection == player.connection && player.reconnectAttempts == 0)
        #expect(dash.mirroredResources == 7 && dash.recoveries == 0)
        #expect(player.progress.videoFrames == 144 && player.progress.audioBuffers > 275)
        #expect(probe.changed && probe.orderedStamps && probe.maxStamp >= 22)
        #expect(probe.signalSeconds >= 5.5 && probe.maximumAudioGap < 0.001)
      }
    }

    @Test(.enabled(if: enabled))
    func cancelMirror() async throws {
      let trial = try Outage()
      let task = Task { try await XVPMedia.inspect(trial.stream("plain"), options: trial.options) }
      defer { task.cancel() }
      let deadline = ContinuousClock.now + .seconds(2)
      while try await trial.counts()["denied"] == 0 {
        guard ContinuousClock.now < deadline else { throw XVPError.timedOut }
        try await Task.sleep(for: .milliseconds(5))
      }
      task.cancel()
      await #expect(throws: CancellationError.self) { try await task.value }
      try await Task.sleep(for: .milliseconds(250))
      let counts = try await trial.counts()
      #expect(counts["mirror"] == 0 && counts["denied"] == 1)
    }

    @Test(.enabled(if: enabled))
    func mirrorRefusals() async throws {
      let trial = try Outage()
      let url = trial.stream("plain")
      for endpoint in [
        trial.source.absoluteString, trial.mirror.absoluteString + "/path", "http://example.org",
        trial.mirror.absoluteString + "?secret=1",
      ] {
        var settings = trial.options
        let parsed = try #require(URL(string: endpoint))
        settings.adaptiveMirrorOrigin = parsed
        await #expect(throws: XVPError.playbackFailed(code: -1)) {
          try await XVPMedia.inspect(url, options: settings)
        }
      }
      var headers = trial.options
      headers.headers = ["X-Private": "secret"]
      await #expect(throws: XVPError.playbackFailed(code: -1)) {
        try await XVPMedia.inspect(url, options: headers)
      }
      let rejected = try await trial.counts()
      #expect(rejected.values.allSatisfy { $0 == 0 })
      for mode in ["manifest", "denied", "signed", "later", "redirect", "backredirect", "wrong"] {
        let item = try Outage()
        await #expect(throws: XVPError.self) {
          try await XVPMedia.inspect(item.stream(mode), options: item.options)
        }
        let counts = try await item.counts()
        print("XVP MIRROR refused \(mode) \(counts)")
        #expect(counts["mirror"] == (["backredirect", "wrong"].contains(mode) ? 1 : 0))
        #expect(counts["invalid"] == 0)
      }
    }
  }
#endif
