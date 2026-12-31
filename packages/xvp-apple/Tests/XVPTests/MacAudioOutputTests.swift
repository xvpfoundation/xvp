#if os(macOS)
  import AVFoundation
  import CoreAudio
  import Testing

  @testable import XVP

  extension CodecTests {
    @Test func quickLookDoesNotOpenAudio() {
      #expect(!Outputs.isFilePreview(nil))
      #expect(!Outputs.isFilePreview(["NSExtensionPointIdentifier": "com.apple.share-services"]))
      #expect(Outputs.isFilePreview(["NSExtensionPointIdentifier": "com.apple.quicklook.preview"]))
    }

    @available(macOS 15, *)
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_MAC_AUDIO"] == "1"),
      arguments: [XVPPlayer.Decoding.native, .software])
    func macOutputSelection(_ route: XVPPlayer.Decoding) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let choices = try await XVPMacAudioOutput.choices()
      let device = try #require(choices.first(where: { $0.isSystemDefault }))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.selectAudioOutput(device)
      let stale = try #require(player.audioWatch)
      try await player.open(clip, decoding: route)
      #expect(player.selectedAudioOutput == device)
      #expect(player.output.audioOutputDeviceUniqueID == device.uid)
      if route == .software {
        let audio = try #require(player.software?.audio)
        #expect(audio.audioOutputDeviceUniqueID == device.uid && audio.isMuted)
      }
      let connection = player.connection
      let invalid = XVPMacAudioOutput(
        name: "", isSystemDefault: false, uid: "fixture-missing", object: device.object)
      await #expect(throws: XVPMacAudioOutput.Failure.unavailable) {
        try await player.selectAudioOutput(invalid)
      }
      #expect(player.audioWatch === stale)
      player.play()
      try await wait(player) { player.state == .playing && player.currentTime > 0.1 }
      try await player.selectAudioOutput(nil)
      #expect(player.output.audioOutputDeviceUniqueID == nil)
      if let renderer = player.software {
        #expect(renderer.defaultAudioWatch != nil)
        #expect(renderer.audio?.audioOutputDeviceUniqueID == device.uid)
      }
      try await player.selectAudioOutput(device)
      player.audioOutputLost(stale)
      try await wait(player) { player.state == .playing && player.currentTime > 0.4 }
      #expect(player.selectedAudioOutput == device && player.connection == connection)
      #expect(player.isMuted && player.wantsPlayback)
      let current = try #require(player.audioWatch)
      player.audioOutputLost(current)
      try await wait(player) { player.state == .paused }
      #expect(!player.wantsPlayback && player.selectedAudioOutput == nil)
      if let renderer = player.software {
        #expect(renderer.defaultAudioWatch != nil)
        #expect(renderer.audio?.audioOutputDeviceUniqueID == device.uid)
      }
      #expect(player.output.audioOutputDeviceUniqueID == nil)
      #expect(try AudioHardwareSystem.shared.defaultOutputDevice?.id == device.object)
      try await player.shutdown()
    }
  }
#endif
