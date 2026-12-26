#if os(macOS) || targetEnvironment(simulator)
  import AVFAudio
  import Testing

  @testable import XVP
#endif

#if os(macOS) || targetEnvironment(simulator)
  extension CodecTests {
    @Test(arguments: [false, true])
    func decoderLossAfterPlayback(playing: Bool) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer(handleAudioInterruptions: true)
      player.isMuted = true
      defer { player.close() }
      let events = player.events()
      try await player.open(clip, autoplay: true, decoding: .software)
      try await wait(player) { player.currentTime >= 0.6 && player.progress.videoFrames >= 6 }
      if !playing { player.pause() }
      let old = try #require(player.software)
      let id = try #require(player.connection)
      let position = old.position
      try #require(player.options.hardware)
      #if os(macOS)
        try #require(player.progress.usesVideoToolbox && player.progress.audioBuffers > 0)
      #endif
      // Inject an external VideoToolbox decoder failure at the worker boundary,
      // after real PCM and video have both reached the first output.
      player.sampleFailed(-21, output: old, connection: id)
      let replacement = try #require(player.software)
      try #require(replacement !== old && !player.options.hardware)
      let second = try #require(player.connection)
      player.sampleFailed(-21, output: old, connection: second)
      player.sampleFailed(-21, output: replacement, connection: id)
      try await wait(player) {
        player.progress.videoFrames >= 1 && player.progress.audioBuffers > 0
      }
      let resumed = player.currentTime
      #expect(abs(resumed - position) < 0.15 && player.wantsPlayback == playing)
      #expect(!player.progress.usesVideoToolbox && player.reconnectAttempts == 0)
      try await player.seek(to: 2)
      try await wait(player) { player.progress.videoFrames > 0 }
      let sought = player.currentTime
      #expect(abs(sought - 2) < 0.12 && player.wantsPlayback == playing)
      #if os(iOS) || os(tvOS)
        NotificationCenter.default.post(
          name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
      #else
        player.resetSampleOutput()
      #endif
      try await wait(player) {
        player.software !== replacement && player.progress.audioBuffers > 0
          && player.progress.videoFrames > 0
      }
      let third = try #require(player.software)
      let reset = player.currentTime
      #expect(abs(reset - sought) < 0.15 && player.wantsPlayback == playing)
      #expect(
        !player.options.hardware && player.reconnectAttempts == 0 && third.audio?.isMuted == true)
      if !playing { player.play() }
      try await wait(player) { player.currentTime > 2.4 }
      print(
        "XVP DECODER playing=\(playing) at=\(position) resumed=\(resumed) seek=\(sought) reset=\(reset) progress=\(player.currentTime)"
      )
      try await player.shutdown(timeout: .seconds(3))
      var fallbacks = 0
      var resets = 0
      for await event in events {
        if event.kind == .fallback { fallbacks += 1 }
        if event.kind == .outputReset { resets += 1 }
        if case .finished = event.kind { break }
      }
      #expect(fallbacks == 1 && resets == 1)
    }
  }
#endif

#if os(macOS) || targetEnvironment(simulator)
  extension CodecTests {
    @Test(arguments: [-4, -21])
    func decoderLossBudget(_ code: Int) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let events = player.events()
      try await player.open(clip, decoding: .software)
      try await wait(player) { player.progress.videoFrames >= 1 }
      func fail() throws {
        player.sampleFailed(
          code, output: try #require(player.software), connection: try #require(player.connection))
      }
      try fail()
      if code == -21 {
        try await wait(player) { player.progress.videoFrames >= 1 }
        #expect(!player.options.hardware)
        try fail()
      }
      // Rust goes on behind a broken place. A paused viewer sees no change.
      #expect(player.state == .paused && player.error == nil)
      try await player.shutdown(timeout: .seconds(3))
      var count = 0
      for await event in events {
        if event.kind == .fallback { count += 1 }
        if case .finished = event.kind { break }
      }
      #expect(count == (code == -21 ? 1 : 0))
    }
  }
#endif
