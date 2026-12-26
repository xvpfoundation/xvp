#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    #if os(macOS)
      @available(macOS 15, *)
      @Test(
        .enabled(if: ProcessInfo.processInfo.environment["XVP_MAC_AUDIO"] == "1"),
        arguments: [false, true])
    #else
      @Test(arguments: [false, true])
    #endif
    func routeCalibration(interruptions: Bool) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer(handleAudioInterruptions: interruptions)
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      try await player.open(clip, decoding: .native)
      await #expect(throws: XVPError.audioDelayUnavailable) {
        try await player.setRouteLatency(0.1)
      }
      var options = XVPOptions()
      options.audioDelay = 0.035
      options.hardware = false
      try await player.open(clip, decoding: .software, options: options)
      #if os(macOS)
        if interruptions {
          let devices = try await XVPMacAudioOutput.choices()
          let selected = try #require(devices.first(where: { $0.isSystemDefault }))
          try await player.selectAudioOutput(selected)
        }
      #endif
      var offsets: [Double] = []
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        if player?.software === output, sample.imageBuffer == nil,
          let raw = output.progress.audioTimestamp
        {
          offsets.append(sample.presentationTimeStamp.seconds - raw)
        }
      }
      func check(_ expected: Double) async throws {
        offsets = []
        try await player.seek(to: 1.5)
        try await wait(player) { offsets.count >= 3 }
        let worst = offsets.map { abs($0 - expected) }.max() ?? .infinity
        print(
          "XVP ROUTE expected=\(expected) buffers=\(offsets.count) error=\(worst) state=\(player.state)"
        )
        #expect(worst < 0.000025)
        #expect(player.state == .paused)
      }
      try await check(0.035)
      try await player.setRouteLatency(0.12)
      #expect(player.calibratedRouteLatency == 0.12 && player.options.audioDelay == 0.035)
      for invalid in [Double.nan, .infinity, -0.001, 0.201] {
        await #expect(throws: XVPError.audioDelayUnavailable) {
          try await player.setRouteLatency(invalid)
        }
      }
      await #expect(throws: XVPError.audioDelayUnavailable) { try await player.setAudioDelay(-0.1) }
      try await check(-0.085)
      try await player.setAudioDelay(0.06)
      try await check(-0.06)
      player.play()
      try await wait(player) { player.state == .playing && player.currentTime > 1.75 }
      offsets = []
      #if os(macOS)
        if interruptions {
          player.audioOutputLost(try #require(player.audioWatch))
        } else {
          player.invalidateCalibration(try #require(player.calibration))
        }
      #else
        NotificationCenter.default.post(
          name: AVAudioSession.routeChangeNotification, object: nil,
          userInfo: [
            AVAudioSessionRouteChangeReasonKey: AVAudioSession.RouteChangeReason
              .oldDeviceUnavailable
              .rawValue
          ])
      #endif
      #expect(player.calibratedRouteLatency == 0 && player.wantsPlayback == !interruptions)
      try await wait(player) {
        offsets.count >= 3 && player.state == (interruptions ? .paused : .playing)
      }
      #expect(offsets.allSatisfy { abs($0 - 0.06) < 0.000025 })
      player.pause()
      try await check(0.06)
      try await player.setRouteLatency(0.15)
      try await player.setRouteLatency(0)
      try await check(0.06)
      try await player.setRouteLatency(0.12)
      let duringSeek = Task { @MainActor in
        #expect(player.requestedPosition == 1.25)
        #if os(macOS)
          if let current = player.calibration { player.invalidateCalibration(current) }
        #else
          NotificationCenter.default.post(name: AVAudioSession.routeChangeNotification, object: nil)
        #endif
      }
      try await player.seek(to: 1.25)
      await duringSeek.value
      #expect(player.calibratedRouteLatency == 0 && abs(player.currentTime - 1.25) < 0.05)
      try await check(0.06)
      try await player.setRouteLatency(0.12)
      #if os(macOS)
        player.resetSampleOutput()
      #else
        NotificationCenter.default.post(
          name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
      #endif
      try await wait(player) {
        player.calibratedRouteLatency == 0 && player.software?.ready == true
      }
      try await check(0.06)
      #if os(macOS)
        let choices = try await XVPMacAudioOutput.choices()
        let selected = try #require(choices.first(where: { $0.isSystemDefault }))
        try await player.setRouteLatency(0.12)
        let stale = try #require(player.calibration)
        try await player.selectAudioOutput(selected)
        #expect(player.calibratedRouteLatency == 0)
        try await wait(player) { player.software?.ready == true }
        try await check(0.06)
        try await player.setRouteLatency(0.12)
        player.invalidateCalibration(stale)
        #expect(player.calibratedRouteLatency == 0.12)
        try await check(-0.06)
        try await player.selectAudioOutput(nil)
        #expect(player.calibratedRouteLatency == 0)
        try await wait(player) { player.software?.ready == true }
        try await check(0.06)
      #endif
      let cancelled = Task { try await player.setRouteLatency(0.12) }
      cancelled.cancel()
      await #expect(throws: CancellationError.self) { try await cancelled.value }
      #expect(player.calibratedRouteLatency == 0)
      try await player.setRouteLatency(0.12)
      try await player.open(clip, decoding: .software, options: options)
      #expect(player.calibratedRouteLatency == 0)
      try await check(0.035)
      try await player.shutdown(timeout: .seconds(2))
    }
  }
#endif
