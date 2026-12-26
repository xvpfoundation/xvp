#if os(macOS)
  import AVFoundation
  import CoreAudio
  import Testing

  @testable import XVP

  extension CodecTests {
    @available(macOS 15, *)
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_MAC_EXTERNAL_AUDIO"] == "1"),
      arguments: [XVPPlayer.Decoding.native, .software])
    func wiredAudioHandoff(_ route: XVPPlayer.Decoding) async throws {
      let system = AudioHardwareSystem.shared
      let devices = try system.devices
      let outputs = try await XVPMacAudioOutput.choices()
      let local = try #require(outputs.first { $0.isSystemDefault })
      let wired = try #require(
        outputs.first { choice in
          guard !choice.isSystemDefault,
            let device = devices.first(where: { $0.id == choice.object }),
            let transport = try? device.transportType
          else { return false }
          return [kAudioDeviceTransportTypeDisplayPort, kAudioDeviceTransportTypeHDMI].contains(
            transport)
        })
      for choice in [local, wired] {
        let device = try #require(devices.first { $0.id == choice.object })
        for stream in try device.streams where try stream.direction == .output {
          let formats = try stream.availablePhysicalFormats.map { $0.mFormat }
          let compressed = formats.filter { $0.mFormatID != kAudioFormatLinearPCM }
          let channels = formats.map(\.mChannelsPerFrame).max() ?? 0
          print(
            "XVP OUTPUT default=\(choice.isSystemDefault) formats=\(formats.count) nonPCM=\(compressed.count) channels=\(channels)"
          )
        }
      }
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(clip, autoplay: true, decoding: route)
      try await wait(player) { player.state == .playing && player.currentTime >= 0.2 }
      let connection = try #require(player.connection)
      let item = player.output.currentItem
      let reader = player.software
      for (step, choice) in [wired, local, wired, nil].enumerated() {
        let position = player.currentTime
        let start = ContinuousClock.now
        try await player.selectAudioOutput(choice)
        let expected = choice ?? local
        let selected = player.selectedAudioOutput?.uid == choice?.uid
        let nativeID = player.output.audioOutputDeviceUniqueID == choice?.uid
        try #require(selected && nativeID && player.output.isMuted)
        if let reader {
          let output = try #require(reader.audio)
          let pinned = output.audioOutputDeviceUniqueID == expected.uid
          try #require(pinned && output.isMuted)
        }
        try await wait(player, timeout: .seconds(2)) {
          player.state == .playing && player.currentTime >= position + 0.2
        }
        let elapsed = start.duration(to: .now)
        print(
          "XVP HANDOFF reader=\(reader != nil) step=\(step) position=\(position) next=\(player.currentTime) elapsed=\(elapsed)"
        )
        #expect(player.connection == connection && player.wantsPlayback)
        #expect(player.software === reader && player.output.currentItem === item)
        #expect(player.reconnectAttempts == 0)
        let unchanged = try system.defaultOutputDevice?.id == local.object
        try #require(unchanged)
      }
      try await player.shutdown(timeout: .seconds(2))
    }
  }
#endif
