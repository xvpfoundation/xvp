#if os(iOS) || (DEBUG && (os(macOS) || os(tvOS)))
  import AVFoundation
  import Darwin
  import Testing

  @testable import XVP

  enum PlaybackProbe {
    #if os(macOS)
      static let host = "macos"
      static let prefix = "XVP_MACOS_"
    #elseif os(tvOS)
      #if targetEnvironment(simulator)
        static let host = "tvos-simulator"
      #else
        static let host = "tvos-device"
      #endif
      static let prefix = "XVP_TVOS_"
    #else
      #if targetEnvironment(simulator)
        static let host = "ios-simulator"
      #else
        static let host = "ios-device"
      #endif
      static let prefix = "XVP_IOS_"
    #endif

    // An explicit choice requires every submitted picture to use that path.
    // Each probe keeps its original default when no decoder is specified.
    static func videoToolbox() throws -> Bool? {
      let key = prefix + "DECODER"
      if let mode = ProcessInfo.processInfo.environment[key] {
        try #require(
          ["cpu", "videotoolbox"].contains(mode),
          "\(key) must be cpu or videotoolbox")
        return mode == "videotoolbox"
      }
      return nil
    }
  }

  // Keep the measurements opt-in. The process also runs Swift Testing, and
  // native media services can consume CPU and memory in other processes.
  extension CodecTests {
    private struct Submissions: Encodable {
      var cpuFrames = 0
      var videoToolboxFrames = 0
    }

    private struct Trial: Encodable {
      let host: String
      let pair: Int
      let order: Int
      let path: String
      let submissions: Submissions?
      let openMs: Double
      let clock200Ms: Double
      let pausedSeekMs: Double
      let seekErrorMs: Double
      let processCPUMs: Double
      let footprintBefore: UInt64?
      let footprintAfter: UInt64?
      let thermalState: Int
    }

    func footprint() -> UInt64? {
      var info = task_vm_info_data_t()
      var count = mach_msg_type_number_t(
        MemoryLayout.size(ofValue: info) / MemoryLayout<integer_t>.size)
      let capacity = Int(count)
      let result = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: capacity) { words in
          task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), words, &count)
        }
      }
      return result == KERN_SUCCESS ? info.phys_footprint : nil
    }

    @Test(
      .enabled(if: ProcessInfo.processInfo.environment[PlaybackProbe.prefix + "BENCH_PAIRS"] != nil)
    )
    func pairedLocalPlayback() async throws {
      let raw = ProcessInfo.processInfo.environment[PlaybackProbe.prefix + "BENCH_PAIRS"] ?? ""
      let count = try #require(Int(raw))
      try #require((2...40).contains(count) && count.isMultiple(of: 2), "Use 2...40 even pairs")
      let toolbox = try PlaybackProbe.videoToolbox() ?? false
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let encoder = JSONEncoder()
      encoder.outputFormatting = .sortedKeys
      for pair in 0..<count {
        for order in 0...1 {
          let reader = pair.isMultiple(of: 2) == (order == 0)
          let result = try await measure(
            clip, reader: reader, toolbox: toolbox, pair: pair, order: order)
          print("XVP BENCH " + String(decoding: try encoder.encode(result), as: UTF8.self))
        }
      }
    }

    private func measure(_ clip: URL, reader: Bool, toolbox: Bool, pair: Int, order: Int)
      async throws -> Trial
    {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      #if DEBUG
        var counts: Submissions? = reader ? Submissions() : nil
        if reader {
          SoftwareOutput.observeSubmission = { [weak player] output, sample in
            guard player?.software === output, sample.imageBuffer != nil else { return }
            if output.progress.usesVideoToolbox {
              counts?.videoToolboxFrames += 1
            } else {
              counts?.cpuFrames += 1
            }
          }
        }
        defer { if reader { SoftwareOutput.observeSubmission = nil } }
      #else
        let counts: Submissions? = nil
      #endif
      var options = XVPOptions()
      options.hardware = reader && toolbox
      let before = footprint()
      let cpuStart = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
      let start = DispatchTime.now().uptimeNanoseconds
      try await player.open(
        clip, autoplay: true, decoding: reader ? .software : .native, options: options)
      let opened = DispatchTime.now().uptimeNanoseconds
      try #require((player.software != nil) == reader)
      // Read the underlying clocks on both paths. Observed UI time has a
      // coarser update cadence and introduces a path-dependent delay.
      try await wait(player, timeout: .seconds(10)) {
        let time = player.software?.position ?? player.output.currentTime().seconds
        return player.state == .playing && time >= 0.2
      }
      let advancing = DispatchTime.now().uptimeNanoseconds
      if reader {
        try #require(player.progress.videoFrames > 0 && player.progress.usesVideoToolbox == toolbox)
      }
      player.pause()
      let seek = DispatchTime.now().uptimeNanoseconds
      try await player.seek(to: 2.5)
      let landed = DispatchTime.now().uptimeNanoseconds
      let cpuEnd = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
      let error = abs(player.currentTime - 2.5)
      try #require(player.state == .paused && error < 0.1)
      if let counts {
        try #require(counts.cpuFrames + counts.videoToolboxFrames > 0)
        try #require((toolbox ? counts.cpuFrames : counts.videoToolboxFrames) == 0)
      }
      let path = toolbox ? "rust-videotoolbox" : "rust-cpu"
      let result = Trial(
        host: PlaybackProbe.host, pair: pair, order: order, path: reader ? path : "avplayer",
        submissions: counts,
        openMs: Double(opened - start) / 1e6,
        clock200Ms: Double(advancing - start) / 1e6,
        pausedSeekMs: Double(landed - seek) / 1e6, seekErrorMs: error * 1000,
        processCPUMs: Double(cpuEnd - cpuStart) / 1e6,
        footprintBefore: before, footprintAfter: footprint(),
        thermalState: ProcessInfo.processInfo.thermalState.rawValue)
      try await player.shutdown()
      return result
    }
  }
#endif
