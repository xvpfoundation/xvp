#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing
  #if os(iOS) || os(tvOS)
    import UIKit
  #endif

  @testable import XVP

  // Compare submitted track clocks. A queue trace cannot establish acoustic
  // or displayed sync. Never retain a decoded buffer for the next measurement.
  private struct Timeline {
    var count = 0
    var breaks = 0
    var end: Double?
    var worstGap = 0.0

    mutating func record(_ sample: CMSampleBuffer) {
      count += 1
      let start = sample.presentationTimeStamp.seconds
      let length = sample.duration.seconds
      guard start.isFinite, length.isFinite, length > 0 else {
        breaks += 1
        return
      }
      if let end {
        let gap = abs(start - end)
        worstGap = max(gap, worstGap)
        if gap > 0.003 {
          if breaks < 5 { print("XVP GAP end=\(end) start=\(start) length=\(length)") }
          breaks += 1
        }
      }
      end = start + length
    }
  }

#endif

#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func liveReserveLifecycle() async throws {
      let player = XVPPlayer()
      #expect(!player.prefersLiveDASHReserve)
      player.isMuted = true
      player.prefersLiveDASHReserve = true
      var held: [CVPixelBuffer] = []
      var peak = 0
      var retainPictures = true
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output, let pixels = sample.imageBuffer else { return }
        peak = max(peak, output.reservedSurfaces)
        if retainPictures && held.count < 64 { held.append(pixels) }
      }
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      let epoch = Int(Date.now.timeIntervalSince1970 * 1000)
      let url = try labURL("/media/dvr.mpd?epoch=\(epoch)")
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 9
      try await player.open(url, options: options)
      let output = try #require(player.software)
      #expect(output.reservedSurfaces == 0)
      player.play()
      try await wait(player) { player.currentTime >= 64.7 }
      #expect(peak == 24 && output.reservedSurfaces == 24)
      player.pause()
      try await player.seek(to: 66.5)
      #expect(abs(player.currentTime - 66.5) < 0.1 && player.state == .paused)
      #expect(output.reservedSurfaces == 24)
      retainPictures = false
      held.removeAll()
      player.play()
      try await wait(player) { player.currentTime >= 67 && output.reservedSurfaces > 0 }
      #if os(iOS) || os(tvOS)
        NotificationCenter.default.post(
          name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
      #else
        player.relieveMemoryPressure()
      #endif
      #expect(!player.prefersLiveDASHReserve)
      try await wait(player) { player.currentTime >= 68.5 && output.reservedSurfaces == 0 }
      #expect(peak == 24 && player.state == .playing)
      try await player.shutdown(timeout: .seconds(2))
    }

    // Keep this fault distinct from the uninterrupted rollingLiveSoak gate.
    @Test(
      .enabled(if: ProcessInfo.processInfo.environment[PlaybackProbe.prefix + "LIVE_LOAD"] == "1"))
    func delayedLivePump() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      player.prefersLiveDASHReserve =
        ProcessInfo.processInfo.environment[PlaybackProbe.prefix + "RESERVE"] == "1"
      var audio = Timeline()
      var video = Timeline()
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        if sample.imageBuffer != nil { video.record(sample) } else { audio.record(sample) }
      }
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      let epoch = Int(Date.now.timeIntervalSince1970 * 1000)
      let url = try labURL("/media/dvr.mpd?epoch=\(epoch)")
      var options = XVPOptions()
      options.hardware = false
      options.dashJoinDelay = 9
      try await player.open(url, autoplay: true, decoding: .software, options: options)
      let output = try #require(player.software)
      for (position, delay) in [(64.0, 250), (66.0, 450), (68.0, 650)] {
        try await wait(player) { player.state == .playing && player.currentTime >= position }
        let a = try #require(audio.end) - output.position
        let v = try #require(video.end) - output.position
        let reserved = output.reservedSurfaces
        let full = !output.layer.sampleBufferRenderer.isReadyForMoreMediaData
        let clock = ProcessInfo.processInfo
        let start = clock.systemUptime
        // A suspension would let the pump continue. Simulate a host
        // synchronously occupying the main actor during this interval.
        func occupyMainActor() { Thread.sleep(forTimeInterval: Double(delay) / 1000) }
        occupyMainActor()
        let elapsed = clock.systemUptime - start
        try await wait(player) { player.currentTime >= position + 1.2 && player.state == .playing }
        let stats = try #require(await player.statistics())
        let report = try #require(player.playbackReport())
        let values = try #require(
          JSONSerialization.jsonObject(with: Data(report.utf8)) as? [String: Any])
        let stalls = try #require(values["stalls"] as? Int)
        print(
          "XVP LOAD delay=\(delay) elapsed=\(elapsed) audio=\(a) video=\(v) full=\(full) reserved=\(reserved) stalls=\(stalls) drops=\(stats.droppedFrames ?? -1)"
        )
        #expect(reserved <= 24)
        #expect(min(a, v) >= elapsed && stalls == 0 && stats.droppedFrames == 0)
      }
      #expect(video.breaks == 0 && audio.breaks == 0)
      try await player.shutdown(timeout: .seconds(2))
    }
  }
#endif

#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  extension CodecTests {
    @Test(
      .enabled(
        if: ProcessInfo.processInfo.environment[PlaybackProbe.prefix + "SOAK_SECONDS"] != nil))
    func rollingLiveSoak() async throws {
      let process = ProcessInfo.processInfo
      let seconds = try #require(
        Int(process.environment[PlaybackProbe.prefix + "SOAK_SECONDS"] ?? ""))
      try #require((18...86400).contains(seconds))
      let player = XVPPlayer()
      player.isMuted = true
      player.prefersLiveDASHReserve = process.environment[PlaybackProbe.prefix + "RESERVE"] == "1"
      var video = Timeline()
      var audio = Timeline()
      var accelerated = 0
      var peakReserve = 0
      var peakInterval = 0.0
      var previousSubmit: Double?
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        if sample.imageBuffer != nil {
          video.record(sample)
          let tick = process.systemUptime
          if let previousSubmit { peakInterval = max(peakInterval, tick - previousSubmit) }
          previousSubmit = tick
          peakReserve = max(peakReserve, output.reservedSurfaces)
          if output.progress.usesVideoToolbox { accelerated += 1 }
        } else {
          audio.record(sample)
        }
      }
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }

      let epoch = Int(Date.now.timeIntervalSince1970 * 1000)
      let url = try labURL("/media/dvr.mpd?epoch=\(epoch)")
      var options = XVPOptions()
      options.hardware = false
      let dvr = process.environment[PlaybackProbe.prefix + "SOAK_DVR"] == "1"
      let direct = process.environment[PlaybackProbe.prefix + "SOAK_DIRECT"] == "1"
      try #require(!direct || !dvr)
      if direct { options.dashJoinDelay = 9 }
      let origin = dvr || direct ? 63.0 : 69.0
      let start = process.systemUptime
      try await player.open(url, autoplay: !dvr, decoding: .software, options: options)
      if dvr {
        // The initial paused seek legitimately replaces the 69 s preroll.
        video = Timeline()
        audio = Timeline()
        try await player.seek(to: origin)
        player.play()
      }
      try await wait(player) { player.state == .playing && player.currentTime > origin + 0.25 }
      let connection = try #require(player.connection)
      let baseline = try #require(footprint())
      var peak = baseline
      var previous = player.currentTime
      var stagnant = 0
      var buffering = 0
      var maxDrift = 0.0
      var maxSkew = 0.0
      var nextLog = 0.0
      var elapsed = 0.0
      repeat {
        try await Task.sleep(for: .seconds(1))
        elapsed = process.systemUptime - start
        let now = player.currentTime
        let memory = try #require(footprint())
        peak = max(peak, memory)
        if now <= previous + 0.1 { stagnant += 1 }
        if player.state != .playing { buffering += 1 }
        previous = now
        let drift = elapsed - (now - origin)
        maxDrift = max(maxDrift, abs(drift))
        if let a = audio.end, let v = video.end { maxSkew = max(maxSkew, abs(a - v)) }
        if elapsed >= nextLog || elapsed >= Double(seconds) || player.connection != connection
          || player.state != .playing
        {

          let upper = player.seekableRange?.upperBound ?? -1
          let stats = await player.statistics()
          print(
            "XVP SOAK seconds=\(elapsed) position=\(now) edge=\(upper) delay=\(upper - now) "
              + "state=\(player.state) stagnant=\(stagnant) buffering=\(buffering) "
              + "video=\(video.count) audio=\(audio.count) gaps=\(video.breaks)/\(audio.breaks) "
              + "worst=\(video.worstGap)/\(audio.worstGap) skew=\(maxSkew) drift=\(maxDrift) "
              + "peakReserve=\(peakReserve) peakInterval=\(peakInterval) "
              + "audioLead=\((audio.end ?? 0) - now) videoLead=\((video.end ?? 0) - now) "
              + "bytes=\(memory) baseline=\(baseline) peak=\(peak) vt=\(accelerated) "
              + "drops=\(stats?.droppedFrames ?? -1) corrupt=\(stats?.corruptedFrames ?? -1)")
          nextLog = elapsed + (seconds <= 60 ? 1 : 30)
        }
        try #require(player.connection == connection && player.isLive)
        try #require(player.reconnectAttempts == 0 && stagnant < 10)
        try #require(peak <= baseline + 128 * 1024 * 1024)
      } while elapsed < Double(seconds)

      let stats = try #require(await player.statistics())
      let report = try #require(player.playbackReport())
      let values = try #require(
        JSONSerialization.jsonObject(with: Data(report.utf8)) as? [String: Any])
      let stalls = try #require(values["stalls"] as? Int)
      let stalledMs = try #require(values["stalledMs"] as? Int)
      print("XVP SOAK stalls=\(stalls) stalledMs=\(stalledMs)")
      #expect(stalls == 0 && stalledMs == 0)
      #expect(stats.droppedFrames == 0 && stats.corruptedFrames == 0)
      #expect(video.breaks == 0 && audio.breaks == 0)
      #expect(video.count >= (seconds - 2) * 24 && audio.count >= (seconds - 2) * 40)
      #expect(accelerated == 0)
      if player.prefersLiveDASHReserve {
        #expect((1...24).contains(peakReserve))
      } else {
        #expect(peakReserve == 0)
      }
      #expect(buffering == 0 && stagnant == 0)
      #expect(maxDrift <= 2 && maxSkew <= 0.5)
      #expect(peak <= baseline + 64 * 1024 * 1024)
      try await player.shutdown(timeout: .seconds(2))
      let final = try #require(footprint())
      print("XVP SOAK shutdown bytes=\(final) seconds=\(seconds)")
    }
  }
#endif
