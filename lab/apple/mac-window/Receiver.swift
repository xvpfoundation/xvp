#if compiler(>=6.4)
  import AVFoundation
  import AppKit
  import XVP

  @available(macOS 27, *)
  private struct ReceiverStats: Sendable {
    var audio = 0
    var pcm = 0
    var lateAudio = 0
    var count = 0
    var late = 0
    var worst = Double.infinity
  }

  @available(macOS 27, *)
  // Each trial owns a fresh synchronizer and actor. The same code runs
  // on the main executor and on a private serial executor.
  private actor Sink {
    private nonisolated let queue = DispatchSerialQueue(label: "XVP receiver")
    private nonisolated let main: Bool
    nonisolated var unownedExecutor: UnownedSerialExecutor {
      main ? MainActor.shared.unownedExecutor : queue.asUnownedSerialExecutor()
    }
    let video: AVSampleBufferVideoRenderer.Receiver
    let audio: AVSampleBufferAudioRenderer.Receiver
    let clock: AVSampleBufferRenderSynchronizer
    let hardware: Bool
    var stats = ReceiverStats()
    init(
      video: sending AVSampleBufferVideoRenderer.Receiver,
      audio: sending AVSampleBufferAudioRenderer.Receiver,
      clock: AVSampleBufferRenderSynchronizer, main: Bool, hardware: Bool
    ) {
      self.video = video
      self.audio = audio
      self.clock = clock
      self.main = main
      self.hardware = hardware
    }

    func submit(_ value: sending XVPDecodedSample) async throws -> Bool {
      switch value {
      case .audio(let buffer):
        guard CMSampleBufferDataIsReady(buffer) else { throw Invalid("Unready sound") }
        let sample = CMReadySampleBuffer(unsafeBuffer: buffer)
        try await submitAudio(sample)
      case .video(let buffer, let vt):
        guard vt == hardware, CMSampleBufferDataIsReady(buffer), let image = buffer.imageBuffer,
          CVPixelBufferGetWidth(image) == 3840, CVPixelBufferGetHeight(image) == 2160
        else { throw Invalid("Wrong route") }
        let sample = CMReadySampleBuffer(unsafeBuffer: buffer)
        try await submitVideo(sample)
      }
      return true
    }

    private typealias Ready = CMReadySampleBuffer<CMSampleBuffer.DynamicContent>

    private func submitAudio(_ sample: Ready) async throws {
      let result = try await audio.enqueue(sample)
      guard case .enqueued = result else {
        if case .cancelledDueToFlush = result, Task.isCancelled { throw CancellationError() }
        throw Invalid("Rejected sound")
      }
      stats.audio += 1
      if clock.rate > 0 && sample.presentationTimeStamp.seconds < clock.currentTime().seconds {
        stats.lateAudio += 1
      }
    }

    private func submitVideo(_ sample: Ready) async throws {
      let result = try await video.enqueue(sample)
      guard case .enqueued = result else {
        if case .cancelledDueToFlush = result, Task.isCancelled { throw CancellationError() }
        throw Invalid("Rejected picture")
      }
      stats.count += 1
      if stats.count == 4 { clock.setRate(1, time: .zero) }
      if stats.count > 4 {
        let lead = sample.presentationTimeStamp.seconds - clock.currentTime().seconds
        stats.worst = min(lead, stats.worst)
        if lead < 0 { stats.late += 1 }
      }
    }

    // The control bypasses the XVP reader. Both track providers use this
    // same executor and the same receivers. AVAssetReader groups PCM
    // differently, so count actual sample frames separately.
    func native(_ file: URL) async throws {
      let asset = AVURLAsset(url: file)
      let reader = try AVAssetReader(asset: asset)
      guard let picture = try await asset.loadTracks(withMediaType: .video).first,
        let sound = try await asset.loadTracks(withMediaType: .audio).first
      else { throw Invalid("Missing control track") }
      let videoOutput = AVAssetReaderTrackOutput(
        track: picture,
        outputSettings: [
          kCVPixelBufferPixelFormatTypeKey as String:
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
        ])
      let audioOutput = AVAssetReaderTrackOutput(
        track: sound,
        outputSettings: [
          AVFormatIDKey: kAudioFormatLinearPCM, AVLinearPCMBitDepthKey: 16,
          AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
          AVLinearPCMIsNonInterleaved: false,
        ])
      videoOutput.alwaysCopiesSampleData = false
      audioOutput.alwaysCopiesSampleData = false
      let vp = reader.outputProvider(for: videoOutput)
      let ap = reader.outputProvider(for: audioOutput)
      try reader.start()
      defer { reader.cancelReading() }
      var v = try await vp.next()
      var a = try await ap.next()
      while let frame = v, let block = a {
        try Task.checkCancellation()
        if frame.presentationTimeStamp <= block.presentationTimeStamp {
          try frame.withUnsafeSampleBuffer { buffer in
            guard let image = buffer.imageBuffer, CVPixelBufferGetWidth(image) == 3840,
              CVPixelBufferGetHeight(image) == 2160,
              CVPixelBufferGetPixelFormatType(image)
                == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
            else { throw Invalid("Wrong control picture") }
          }
          try await submitVideo(frame)
          v = try await vp.next()
        } else {
          let count = try block.withUnsafeSampleBuffer { buffer in
            guard let desc = buffer.formatDescription?.audioStreamBasicDescription,
              desc.mFormatID == kAudioFormatLinearPCM, desc.mSampleRate == 48000,
              desc.mChannelsPerFrame == 2, desc.mBytesPerFrame == 4, buffer.numSamples > 0
            else { throw Invalid("Wrong control audio") }
            return buffer.numSamples
          }
          try await submitAudio(block)
          stats.pcm += count
          a = try await ap.next()
        }
      }
      try Task.checkCancellation()
      throw Invalid("Early native EOF")
    }
    func stop() async -> ReceiverStats {
      audio.flush()
      await video.flush(removingDisplayedImage: true)
      return stats
    }
  }
  @available(macOS 27, *)
  @MainActor
  func measureReceiver(_ file: String, route: String, sustained: Bool) async throws {
    guard ["vt", "cpu", "asset"].contains(route) else { throw Invalid("Unknown decoder") }
    var clean = true
    let seconds = sustained ? 120 : 12
    let url = URL(fileURLWithPath: file)
    guard let screen = NSScreen.screens.first else { throw Invalid("Missing display") }
    for background in (sustained ? [true] : [false, true, true, false]) {
      let layer = AVSampleBufferDisplayLayer()
      let visibility = WindowVisibility(requireDisplay: true)
      let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 400, height: 225), styleMask: .titled,
        backing: .buffered, defer: false)
      window.title = "XVP · Receiver timing"
      window.isReleasedWhenClosed = false
      window.isRestorable = false
      window.hidesOnDeactivate = false
      window.level = .floating
      window.delegate = visibility
      guard let view = window.contentView else { throw Invalid("Missing view") }
      view.wantsLayer = true
      layer.frame = view.bounds
      view.layer?.addSublayer(layer)
      let rect = screen.visibleFrame
      window.setFrameTopLeftPoint(NSPoint(x: rect.maxX - 418, y: rect.maxY - 20))
      window.orderFrontRegardless()
      defer {
        window.delegate = nil
        window.close()
      }
      try await visibility.begin(window)
      let clock = AVSampleBufferRenderSynchronizer()
      let renderer = layer.sampleBufferRenderer
      let audio = AVSampleBufferAudioRenderer()
      audio.isMuted = true
      clock.setRate(0, time: .zero)
      let sink = Sink(
        video: clock.sampleBufferReceiver(adding: renderer),
        audio: clock.sampleBufferReceiver(adding: audio), clock: clock, main: !background,
        hardware: route == "vt")
      var options = XVPOptions()
      options.hardware = route == "vt"
      let startUsage = try processUsage()
      var peak = startUsage.ri_phys_footprint
      let cpu = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
      let task = Task {
        do {
          if route == "asset" { try await sink.native(url) }
          _ = try await XVPMedia.consumeSamples(url, options: options) {
            (value: sending XVPDecodedSample) in
            try await sink.submit(value)
          }
          throw Invalid("Unexpected end")
        } catch is CancellationError {
          guard Task.isCancelled else { throw Invalid("Unexpected cancellation") }
        }
        return await sink.stop()
      }
      defer { task.cancel() }
      var drops = 0
      let deadline = ContinuousClock.now + .seconds(seconds + 6)
      for second in 1...seconds {
        while clock.currentTime().seconds < Double(second) && ContinuousClock.now < deadline {
          try await Task.sleep(for: .milliseconds(5))
        }
        guard ContinuousClock.now < deadline else { throw Invalid("Timebase did not advance") }
        try visibility.check(window)
        guard window.screen === screen, layer.isReadyForDisplay, layer.superlayer != nil,
          !layer.isHidden
        else { throw Invalid("Lost window or layer") }
        peak = max(peak, try processUsage().ri_phys_footprint)
        // Sample before each injected pause. A later delta localizes
        // new losses to one interval without inferring their cause.
        guard let check = await renderer.videoPerformanceMetrics,
          check.numberOfDroppedFrames >= drops
        else { throw Invalid("Missing or reset frame counters") }
        if check.numberOfDroppedFrames > drops {
          print(
            "XVP RECEIVER second=\(second) newDrops=\(check.numberOfDroppedFrames - drops) total=\(check.totalNumberOfFrames)"
          )
          drops = check.numberOfDroppedFrames
        }
        if second == 3 || second == 8 {
          let before = clock.currentTime().seconds
          usleep(187_000)
          let elapsed = clock.currentTime().seconds - before
          print("XVP RECEIVER pause=\(before) clock=\(elapsed)")
          guard elapsed >= 0.180 else { throw Invalid("Stopped timebase") }
        }
      }
      guard let metrics = await renderer.videoPerformanceMetrics else {
        throw Invalid("Missing metrics")
      }
      clock.rate = 0
      task.cancel()
      let result = try await task.value
      try visibility.check(window)
      let usage = try processUsage()
      guard usage.ri_energy_nj >= startUsage.ri_energy_nj,
        usage.ri_interrupt_wkups >= startUsage.ri_interrupt_wkups,
        metrics.numberOfDroppedFrames >= drops
      else { throw Invalid("Counters reset during trial") }
      let cpuNS = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID) - cpu
      if route == "asset" {
        print("XVP RECEIVER nativePCM=\(result.pcm)")
      }
      print(
        "XVP RECEIVER route=\(route) background=\(background) audio=\(result.audio) lateAudio=\(result.lateAudio) delivered=\(result.count) late=\(result.late) worst=\(result.worst) total=\(metrics.totalNumberOfFrames) drops=\(metrics.numberOfDroppedFrames) corrupt=\(metrics.numberOfCorruptedFrames) checks=\(visibility.checks) cpuNS=\(cpuNS) peak=\(peak) energyNJ=\(usage.ri_energy_nj - startUsage.ri_energy_nj) wakeups=\(usage.ri_interrupt_wkups - startUsage.ri_interrupt_wkups)"
      )
      let expected = seconds * 60
      guard (expected..<(expected + 60)).contains(result.count),
        route == "asset"
          ? result.pcm >= seconds * 48000 && result.audio > 0 : result.audio >= seconds * 46,
        metrics.totalNumberOfFrames >= expected - 1
      else { throw Invalid("Wrong sample count") }
      if background
        && (result.late != 0 || result.lateAudio != 0 || metrics.numberOfDroppedFrames != 0
          || metrics.numberOfCorruptedFrames != 0)
      {
        clean = false
      }
    }
    print("XVP RECEIVER finished backgroundClean=\(clean)")
  }
#endif
