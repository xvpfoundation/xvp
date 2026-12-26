#if DEBUG
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(arguments: [XVPPlayer.Decoding.native, .software])
    func skipMeasuredSilence(_ path: XVPPlayer.Decoding) async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      for pair: [Int16] in [[0, 13000], [-3000, 3000]] {
        let file = try channelFile(pair, quietMilliseconds: 700)
        defer { try? FileManager.default.removeItem(at: file) }
        try await player.open(file, decoding: path)
        let connection = player.connection
        let worker = player.software?.worker
        let item = player.output.currentItem
        #expect(player.usesSoftwareDecoding == (path == .software))
        #expect(try await player.skipSilence(minimum: 0.8) == nil)
        #expect(player.currentTime < 0.001)
        try await player.seek(to: 0.125)
        let target = try #require(try await player.skipSilence())
        print("XVP SILENCE \(path) \(pair) target=\(target)")
        #expect(abs(target - 0.62) < 0.001)
        #expect(player.connection == connection && player.output.currentItem === item)
        #expect(player.software?.worker == worker)
        #expect(player.state == .paused && !player.wantsPlayback)
        #expect(try await player.skipSilence() == nil)
        player.play()
        try await wait(player) { player.currentTime > 0.75 }
        await #expect(throws: XVPError.seekUnavailable) { try await player.skipSilence() }
        try await player.shutdown(timeout: .seconds(3))
      }
    }

    @Test(arguments: [XVPPlayer.Decoding.native, .software])
    func silenceWithoutTarget(_ path: XVPPlayer.Decoding) async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      for pair: [Int16] in [[0, 0], [100, 100], [1500, 0]] {
        let file = try channelFile(pair)
        defer { try? FileManager.default.removeItem(at: file) }
        try await player.open(file, decoding: path)
        #expect(try await player.skipSilence() == nil)
        #expect(player.currentTime < 0.001 && player.state == .paused)
        try await player.shutdown(timeout: .seconds(3))
      }
      let video = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
      try await player.open(video, decoding: path)
      await #expect(throws: XVPError.self) { try await player.skipSilence() }
      #expect(player.currentTime < 0.001 && player.state == .paused)
    }

    @Test func silenceOwnership() async throws {
      let file = try channelFile([300, -300], quietMilliseconds: 700)
      defer { try? FileManager.default.removeItem(at: file) }
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(file, decoding: .software)
      for value in [Double.nan, -91, -29] {
        await #expect(throws: XVPError.seekUnavailable) {
          try await player.skipSilence(thresholdDB: value)
        }
      }
      #expect(try await player.skipSilence(thresholdDB: -30) == nil)
      for action in 0..<4 {
        let task = Task { try await player.skipSilence() }
        let deadline = ContinuousClock.now + .seconds(1)
        while !player.scanningSilence {
          try #require(ContinuousClock.now < deadline)
          await Task.yield()
        }
        switch action {
        case 0: task.cancel()
        case 1: player.pause()
        case 2: try await player.seek(to: 0.1)
        default: try await player.open(file, decoding: .software)
        }
        await #expect(throws: CancellationError.self) { try await task.value }
        #expect(!player.scanningSilence && player.state == .paused)
        #expect(abs(player.currentTime - (action == 2 ? 0.1 : 0)) < 0.001)
      }
      try await player.shutdown(timeout: .seconds(3))
    }
  }
#endif
