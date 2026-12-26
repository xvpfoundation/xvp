#if os(iOS)
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test func audioOutputChoices() throws {
      let session = AVAudioSession.sharedInstance()
      let category = session.category
      let ports = session.currentRoute.outputs.map(\.uid)
      let missing = ["offline-\(UUID())"]
      let mock = XVPAudioOutput.choices(
        category: .playAndRecord, ports: missing,
        sources: [(1, "Left"), (2, "Right"), (3, "Duplicate"), (3, "Ambiguous")])
      #expect(mock.map(\.kind) == [.automatic, .speaker, .accessory("Left"), .accessory("Right")])
      for output in mock {
        #expect(throws: XVPAudioOutput.Failure.unavailable) { try output.select() }
      }
      #expect(XVPAudioOutput.choices(category: .playback, ports: missing, sources: []).isEmpty)
      #expect(XVPAudioOutput.choices(category: .playAndRecord, ports: [], sources: []).isEmpty)
      let stale = try #require(
        XVPAudioOutput.choices(category: category, ports: missing, sources: [(-1, "Missing")])
          .last)
      #expect(throws: XVPAudioOutput.Failure.unavailable) { try stale.select() }
      #expect(session.category == category && session.currentRoute.outputs.map(\.uid) == ports)
    }

    #if DEBUG && targetEnvironment(simulator)
      @Test(
        .enabled(if: ProcessInfo.processInfo.environment["XVP_SPEAKER"] == "1"),
        arguments: [XVPPlayer.Decoding.native, .software])
      func temporarySpeaker(_ decoding: XVPPlayer.Decoding) async throws {
        let session = AVAudioSession.sharedInstance()
        let category = session.category
        let mode = session.mode
        let options = session.categoryOptions
        let player = XVPPlayer()
        player.isMuted = true
        defer {
          player.close()
          try? session.overrideOutputAudioPort(.none)
          try? session.setCategory(category, mode: mode, options: options)
        }
        let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
        try session.setCategory(.playback)
        #expect(!XVPAudioOutput.choices.contains { $0.kind == .speaker })
        try session.setCategory(.playAndRecord)
        try await player.open(clip, decoding: decoding)
        player.play()
        try await wait(player) { player.state == .playing && player.currentTime > 0.1 }
        func route() -> [String] { session.currentRoute.outputs.map { $0.portType.rawValue } }
        let before = route()
        let speaker = try #require(XVPAudioOutput.choices.first { $0.kind == .speaker })
        try speaker.select()
        let first = player.currentTime
        try await wait(player) { player.currentTime > first + 0.2 }
        let selected = route()
        #expect(session.currentRoute.outputs.contains { $0.portType == .builtInSpeaker })
        let restore = try #require(XVPAudioOutput.choices.first { $0.kind == .automatic })
        try restore.select()
        let second = player.currentTime
        try await wait(player) { player.currentTime > second + 0.2 }
        print(
          "XVP SPEAKER path=\(decoding) before=\(before) selected=\(selected) restored=\(route()) position=\(player.currentTime)"
        )
        #expect(player.state == .playing && player.isMuted && session.category == .playAndRecord)
        try session.setCategory(.playback)
        #expect(throws: XVPAudioOutput.Failure.unavailable) { try speaker.select() }
      }
    #endif
  }
#endif
