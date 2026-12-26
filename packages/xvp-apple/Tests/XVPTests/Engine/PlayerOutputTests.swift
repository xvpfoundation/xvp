#if os(macOS)
  import AVFoundation
  import CoreAudio
  import Testing

  @testable import XVP

  /// Where the sound of a player goes. They need a Mac with an output for sound.
  @Suite(
    .serialized, .timeLimit(.minutes(1)),
    .enabled(if: ProcessInfo.processInfo.environment["XVP_MAC_AUDIO"] == "1"))
  @MainActor struct PlayerOutputTests {
    private struct Stalled: Error, CustomStringConvertible { let description: String }

    private func wait(
      _ player: Player, _ reason: String, until isTrue: () async -> Bool
    ) async throws {
      let deadline = ContinuousClock.now + .seconds(10)
      while await !isTrue() {
        if case .failed(let error) = player.status { throw error }
        guard ContinuousClock.now < deadline else {
          throw Stalled(description: "\(reason): \(player.status) at \(player.currentTime)")
        }
        try await Task.sleep(for: .milliseconds(10))
      }
    }

    private func device() async throws -> XVPMacAudioOutput {
      try #require(try await XVPMacAudioOutput.choices().first { $0.isSystemDefault })
    }

    /// The device that the renderer of the route has.
    private func used(_ player: Player) async -> String? {
      if let engine = player.route as? EngineRoute { return await engine.soundDevice }
      guard let classic = (player.route as? ClassicRoute)?.player else { return nil }
      return classic.software.map { $0.audio?.audioOutputDeviceUniqueID }
        ?? classic.output.audioOutputDeviceUniqueID
    }

    @Test(arguments: [PlaybackRoute.engine, .reader, .system])
    func everyRouteUsesTheDevice(_ route: PlaybackRoute) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let device = try await device()
      let player = Player()
      defer { player.close() }
      player.isMuted = true
      #expect(player.audioOutput == nil)
      try await player.selectAudioOutput(device)
      #expect(player.audioOutput == device)
      var options = PlaybackOptions()
      options.route = route
      try await player.open(clip, options: options, autoplay: true)
      try await wait(player, "plays there") {
        await used(player) == device.uid && player.currentTime > 0.2
      }
      // One that is not there changes nothing.
      let missing = XVPMacAudioOutput(
        name: "", isSystemDefault: false, uid: "missing", object: device.object)
      await #expect(throws: XVPMacAudioOutput.Failure.unavailable) {
        try await player.selectAudioOutput(missing)
      }
      #expect(player.audioOutput == device)
      // Back to the system and to the device again, while it plays.
      try await player.selectAudioOutput(nil)
      #expect(player.audioOutput == nil)
      if route == .engine { try await wait(player, "follows") { await used(player) == nil } }
      let place = player.currentTime
      try await wait(player, "goes on") { player.currentTime > place + 0.3 }
      try await player.selectAudioOutput(device)
      try await wait(player, "comes back") { await used(player) == device.uid }
      #expect(player.isPlaying)
      // It stays for the next source.
      try await player.open(clip, options: options, autoplay: true)
      try await wait(player, "plays there again") {
        await used(player) == device.uid && player.currentTime > 0.2
      }
    }

    /// Nobody else has to listen, whoever cares for interruptions.
    @Test(arguments: [PlaybackRoute.engine, .reader], [true, false])
    func aDeviceThatGoesAwayPausesThePlayer(
      _ route: PlaybackRoute, handlesInterruptions: Bool
    ) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let device = try await device()
      let player = Player()
      defer { player.close() }
      player.isMuted = true
      player.handlesInterruptions = handlesInterruptions
      try await player.selectAudioOutput(device)
      var options = PlaybackOptions()
      options.route = route
      try await player.open(clip, options: options, autoplay: true)
      try await wait(player, "plays") { player.currentTime > 0.3 }
      let watch = try #require(player.audioWatch)
      // Another choice came, so the first device does not matter anymore.
      try await player.selectAudioOutput(device)
      player.outputLost(watch)
      #expect(player.isPlaying && player.audioOutput == device)
      player.outputLost(try #require(player.audioWatch))
      #expect(!player.isPlaying && player.audioOutput == nil)
      try await wait(player, "pauses") { player.status == .paused }
      player.play()
      let place = player.currentTime
      try await wait(player, "goes on") { player.currentTime > place + 0.3 }
    }

    /// The reader takes the device over, and an ad has it too.
    @Test func theDeviceStaysWithTheSound() async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let device = try await device()
      let player = Player()
      defer { player.close() }
      player.isMuted = true
      try await player.open(clip)
      try await player.selectAudioOutput(device)
      player.equalizer = .bass
      try await wait(player, "changes") { player.activeRoute == .reader }
      player.play()
      try await wait(player, "plays there") { await used(player) == device.uid }

      var files = try await StreamMaker(duration: 6).files()
      for (name, data) in try await StreamMaker(duration: 2).files() { files["ad/\(name)"] = data }
      let all = files
      let server = try await MediaServer { request in
        let path = String(request.path.dropFirst())
        guard var data = all[path] else { return .status(404) }
        if path.hasPrefix("v"), path.hasSuffix("index.m3u8") {
          let ad = """
            #EXT-X-DATERANGE:CLASS="com.apple.hls.interstitial",ID="one",\
            START-DATE="2026-12-24T04:00:01Z",\
            X-ASSET-URI="http://\(request.headers["host"] ?? "")/ad/index.m3u8"
            #EXT-X-PROGRAM-DATE-TIME:2026-12-24T04:00:00Z
            #EXT-X-MAP
            """
          data = Data(String(decoding: data, as: UTF8.self).replacing("#EXT-X-MAP", with: ad).utf8)
        }
        let type = path.hasSuffix("m3u8") ? "application/vnd.apple.mpegurl" : "video/mp4"
        return .file(data, for: request, type: type)
      }
      try await player.open(server.url.appending(path: "index.m3u8"), autoplay: true)
      try await wait(player, "the ad") { (player.interstitial?.clock.time ?? 0) > 0.3 }
      let ad = try #require(player.overlay)
      #expect(ad.audioOutput == device)
      #expect(await used(ad) == device.uid)
      try await player.selectAudioOutput(nil)
      #expect(ad.audioOutput == nil)
      try await wait(player, "follows") { await used(ad) == nil }
    }

    @Test func theLastChoiceCounts() async throws {
      let device = try await device()
      let player = Player()
      let first = Task { try await player.selectAudioOutput(device) }
      await Task.yield()
      try await player.selectAudioOutput(nil)
      await #expect(throws: CancellationError.self) { try await first.value }
      #expect(player.audioOutput == nil)
    }
  }
#endif
