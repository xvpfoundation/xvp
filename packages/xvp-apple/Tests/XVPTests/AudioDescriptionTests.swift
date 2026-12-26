#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func describedAudioInReader() async throws {
      let url = try labURL("/roles/mixes.mka")
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      let ordinary = MatrixProbe(captureReference: true)
      ordinary.observe(player)
      try await player.open(url, decoding: .software)
      let tracks = try #require(player.media?.tracks.filter { $0.kind == .audio })
      try #require(tracks.count == 2)
      #expect(tracks.map(\.language) == ["eng", "eng"])
      #expect(tracks.map(\.describesVideo) == [false, true])
      try await verifyTone(ordinary, on: player, hz: 375)
      player.pause()
      await #expect(throws: XVPError.invalidSource) {
        try await player.selectAudioDescription(language: "fra")
      }
      #expect(player.media?.tracks == tracks)
      let cancelled = Task { @MainActor in
        try await player.selectAudioDescription(language: "eng")
      }
      cancelled.cancel()
      await #expect(throws: CancellationError.self) { try await cancelled.value }
      #expect(player.media?.tracks == tracks)
      let described = MatrixProbe(captureReference: true)
      described.observe(player)
      try await player.selectAudioDescription(language: "ENG")
      #expect(player.state == .paused)
      #expect(player.media?.tracks.filter(\.selected).first?.describesVideo == true)
      let current = player.connection
      try await player.selectAudioDescription(language: "eng")
      #expect(player.connection == current)
      try await verifyTone(described, on: player, hz: 750)
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(clip, decoding: .software)
      await #expect(throws: XVPError.invalidSource) {
        try await player.selectAudioDescription(language: "eng")
      }
      #expect(player.media?.tracks.contains { $0.describesVideo == true } == false)
    }

    private func verifyTone(_ probe: MatrixProbe, on player: XVPPlayer, hz: Double) async throws {
      player.play()
      try await wait(player) { probe.pcmSeconds >= 0.45 && player.currentTime > 0.15 }
      let samples = try #require(probe.capture)
      try #require(!probe.unreadable && samples.rate > 0 && samples.left.count >= samples.rate / 3)
      // Count upward crossings away from AAC priming and the seek boundary.
      let window = samples.left.dropFirst(samples.rate / 12).prefix(samples.rate / 4)
      let measured = Double(zip(window, window.dropFirst()).filter { $0 <= 0 && $1 > 0 }.count) * 4
      print("XVP described mix expected=\(hz) measured=\(measured)")
      #expect(abs(measured - hz) <= 8)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func describedAudioInHLS() async throws {
      let url = try labURL("/roles/master.m3u8")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(url, decoding: .native)
      try await wait(player) { player.media != nil }
      let audio = try #require(player.media?.tracks.filter { $0.kind == .audio })
      try #require(audio.count == 2)
      let original = try #require(audio.first { $0.describesVideo == false })
      let described = try #require(audio.first { $0.describesVideo == true })
      #expect(original.language == described.language)
      try await player.select(.audio, id: original.id)
      #expect(player.media?.tracks.contains { $0.selected && $0.describesVideo == true } == false)
      try await player.selectAudioDescription(language: described.language)
      #expect(player.media?.tracks.contains { $0.selected && $0.describesVideo == true } == true)
      player.play()
      try await wait(player) { player.currentTime > 0.25 }
      #expect(!player.usesSoftwareDecoding && player.reconnectAttempts == 0)
    }
  }
#endif
