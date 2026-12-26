#if os(tvOS) && DEBUG && targetEnvironment(simulator)
  import AVFoundation
  import Testing
  import UIKit

  @testable import XVP

  // Core Animation may deliver 60 Hz even when the requested rate is 48,
  // 50 or 120 Hz. Measure the simulator's cadence independently of XVP.
  @MainActor private final class DisplayReference: NSObject {
    private var periods: [Double] = []

    @objc func tick(_ link: CADisplayLink) {
      let interval = link.targetTimestamp - link.timestamp
      if interval > 0 { periods.append(interval) }
    }

    var frequency: Double? {
      guard !periods.isEmpty else { return nil }
      return 1 / periods.sorted()[periods.count / 2]
    }
  }

  extension CodecTests {
    // The test runner has no HDMI display. Exercise the actual display link,
    // layer and sample queue independently of a key window or mode switch.
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_TVOS_RATES"] != nil),
      arguments: [24, 25, 30, 50, 60, 120])
    func televisionCallbackDelivery(fps: Int) async throws {
      let path = try #require(ProcessInfo.processInfo.environment["XVP_TVOS_RATES"])
      let url = URL(filePath: path, directoryHint: .isDirectory).appending(path: "\(fps).mp4")
      let player = XVPPlayer()
      player.isMuted = true
      #expect(!player.prefersMatchingDisplayRate)
      player.prefersMatchingDisplayRate = true
      player.prefersPictureReserve =
        ProcessInfo.processInfo.environment["XVP_TVOS_PICTURE_RESERVE"] == "1"
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = false
      try await player.open(url, decoding: .software, options: options)
      let renderer = try #require(player.software)
      let profile = renderer.displayProfile
      profile.begin()
      defer { profile.end() }
      let surface = SampleView.Surface(frame: CGRect(x: 0, y: 0, width: 320, height: 180))
      surface.attach(renderer.layer)
      surface.layoutIfNeeded()
      defer { surface.attach(nil) }
      let expected = Float(fps < 40 ? fps * 2 : fps)
      let reference = DisplayReference()
      let link = CADisplayLink(target: reference, selector: #selector(DisplayReference.tick(_:)))
      link.preferredFrameRateRange = CAFrameRateRange(
        minimum: 40, maximum: max(60, expected), preferred: expected)
      link.add(to: .main, forMode: .common)
      defer { link.invalidate() }
      player.play()
      let start = ContinuousClock.now
      var peak = 0
      var holds = 0
      var wasHeld = false
      var measured = 0
      var late = 0
      var worstLead = Double.infinity
      var bestLead = -Double.infinity
      var lastSubmission: ContinuousClock.Instant?
      var longestPause = Duration.zero
      SoftwareOutput.observeSubmission = { [weak renderer] output, sample in
        guard renderer === output, sample.imageBuffer != nil else { return }
        let timestamp = ContinuousClock.now
        if let lastSubmission {
          longestPause = max(longestPause, lastSubmission.duration(to: timestamp))
        }
        lastSubmission = timestamp
        let clock = CMTimebaseGetTime(output.layer.sampleBufferRenderer.timebase)
        let lead = sample.presentationTimeStamp.seconds - clock.seconds
        guard lead.isFinite else { return }
        measured += 1
        if lead + sample.duration.seconds <= 0 { late += 1 }
        worstLead = min(worstLead, lead)
        bestLead = max(bestLead, lead)
      }
      defer {
        SoftwareOutput.observeSubmission = nil
        print(
          "XVP TVLEAD input=\(fps) measured=\(measured) late=\(late) worst=\(worstLead) best=\(bestLead) gap=\(longestPause)"
        )
        print(
          "XVP TVQUEUE input=\(fps) reserve=\(player.prefersPictureReserve) peak=\(peak) sampledHolds=\(holds) elapsed=\(start.duration(to: .now))"
        )
      }
      do {
        try await wait(player, timeout: .seconds(4)) {
          peak = max(peak, renderer.reserve.outstanding)
          if renderer.buffering && !wasHeld { holds += 1 }
          wasHeld = renderer.buffering
          return player.currentTime >= 3
        }
      } catch {
        let link = player.displayTiming
        let queue = renderer.layer.sampleBufferRenderer
        print(
          "XVP TVHZ stopped input=\(fps) elapsed=\(start.duration(to: .now)) state=\(player.state) "
            + "position=\(renderer.position) video=\(renderer.videoFrames) held=\(renderer.buffering) "
            + "full=\(!queue.isReadyForMoreMediaData) status=\(queue.status.rawValue) "
            + "hint=\(link?.preferredHz ?? 0) observed=\(link?.observedHz ?? 0) "
            + "callbacks=\(link?.callbacks ?? 0) gap=\(link?.longestInterval ?? 0)"
        )
        throw error
      }
      let stats = try #require(await player.statistics())
      let timing = player.displayTiming
      print(
        "XVP TVHZ input=\(fps) measured=\(renderer.sourceFPS) hint=\(timing?.preferredHz ?? 0) observed=\(timing?.observedHz ?? 0) gap=\(timing?.longestInterval ?? 0) callbacks=\(timing?.callbacks ?? 0) criteria=\(profile.rate) drops=\(stats.droppedFrames ?? -1) vt=\(player.progress.usesVideoToolbox)"
      )
      #expect(!player.progress.usesVideoToolbox && player.state == .playing)
      #expect(profile.rate == (fps <= 60 ? Float(fps) : 0))
      #expect((profile.criteria != nil) == (fps <= 60))
      #expect(stats.droppedFrames == 0 && stats.corruptedFrames == 0)
      #expect(measured > 0 && late == 0)
      #expect(peak <= (player.prefersPictureReserve ? 12 : 0))
      let report = try #require(player.playbackReport())
      let fields = try #require(
        JSONSerialization.jsonObject(with: Data(report.utf8)) as? [String: Any])
      #expect(fields["stalls"] as? Int == 0)
      let sample = try #require(timing)
      #expect(sample.sourceFPS == Float(fps) && sample.preferredHz == expected)
      let observed = try #require(sample.observedHz)
      let delivered = try #require(reference.frequency)
      #expect((39.6...Double(max(60, expected)) * 1.01).contains(delivered))
      #expect(abs(observed - delivered) <= delivered * 0.01)
      #expect(sample.callbacks >= 24 && sample.longestInterval <= 0.05)
      player.close()
      #expect(player.displayTiming == nil && profile.criteria == nil)
    }
  }
#endif
