import AVFoundation
import Darwin
import Testing

@testable import XVP

#if os(macOS)
  import AppKit
#endif

#if DEBUG && (os(macOS) || os(tvOS) || (os(iOS) && targetEnvironment(simulator)))
  #if os(macOS)
    // Darwin accounting for the test process excludes separate media services.
    struct ProcessCounters {
      let energy: UInt64
      let wakeups: UInt64

      init?() {
        var info = rusage_info_v6()
        let capacity = MemoryLayout<rusage_info_v6>.size / MemoryLayout<rusage_info_t?>.stride
        let result = withUnsafeMutablePointer(to: &info) {
          $0.withMemoryRebound(to: rusage_info_t?.self, capacity: capacity) {
            proc_pid_rusage(getpid(), RUSAGE_INFO_V6, $0)
          }
        }
        guard result == 0 else { return nil }
        energy = info.ri_energy_nj
        wakeups = info.ri_interrupt_wkups
      }

      static func report(since start: Self?) -> String {
        let now = Self()
        func delta(_ baseline: UInt64?, _ value: UInt64?) -> String {
          guard let baseline, let value, value >= baseline else { return "unavailable" }
          return String(value - baseline)
        }
        // An all-zero lifetime energy reading cannot establish hardware support.
        let energy = now?.energy == 0 ? "unavailable" : delta(start?.energy, now?.energy)
        let wakeups = delta(start?.wakeups, now?.wakeups)
        return " processEnergyNJ=\(energy) interruptWakeups=\(wakeups)"
      }
    }
  #endif

  // Measure submission continuity without retaining or mapping any decoded surfaces.
  private struct Lane {
    var count = 0
    var end = 0.0
    var errors = 0

    mutating func record(_ sample: CMSampleBuffer) {
      count += 1
      let pts = sample.presentationTimeStamp.seconds
      let duration = sample.duration.seconds
      guard pts.isFinite, duration.isFinite, duration > 0, (pts + duration).isFinite else {
        errors += 1
        return
      }
      if abs(pts - end) > (count == 1 ? 0.05 : 0.003) { errors += 1 }
      if let image = sample.imageBuffer,
        CVPixelBufferGetWidth(image) != 3840 || CVPixelBufferGetHeight(image) != 2160
          || abs(duration - 1 / 60.0) > 0.001
      {
        errors += 1
      }
      end = pts + duration
    }
  }

  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment[PlaybackProbe.prefix + "4K60"] == "1"))
    func sustained4K60Playback() async throws {
      let process = ProcessInfo.processInfo
      let seconds = try #require(
        Int(process.environment[PlaybackProbe.prefix + "4K60_SECONDS"] ?? "120"))
      try #require((5...120).contains(seconds))
      let pinned = try PlaybackProbe.videoToolbox()
      let decoder = pinned.map { $0 ? "videotoolbox" : "cpu" } ?? "automatic"
      let url = try labURL("/bench/4k60.mp4")
      let player = XVPPlayer()
      player.isMuted = true
      var video = Lane()
      var audio = Lane()
      var toolbox = 0
      SoftwareOutput.observeSubmission = { [weak player] output, sample in
        guard player?.software === output else { return }
        if sample.imageBuffer != nil {
          video.record(sample)
          if output.progress.usesVideoToolbox { toolbox += 1 }
        } else {
          audio.record(sample)
        }
      }
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      var options = XVPOptions()
      options.hardware = pinned ?? true
      options.mode = .progressive
      let opening = process.systemUptime
      try await player.open(url, decoding: .software, options: options)
      let output = try #require(player.software)
      let tracks = try #require(player.media?.tracks)
      try #require(tracks.contains { $0.codec == "h264" && $0.width == 3840 && $0.height == 2160 })
      try #require(tracks.contains { $0.kind == .audio && $0.codec == "aac" })
      let host = CALayer()
      #if os(macOS)
        let windowed = process.environment["XVP_MACOS_4K60_WINDOW"] == "1"
        let window: NSWindow?
        if windowed {
          _ = NSApplication.shared
          let surface = SampleView.Surface(frame: NSRect(x: 0, y: 0, width: 960, height: 540))
          surface.wantsLayer = true
          let stage = NSWindow(
            contentRect: surface.bounds, styleMask: [.titled, .resizable],
            backing: .buffered, defer: false)
          stage.isReleasedWhenClosed = false
          stage.title = "XVP · 4K60 source"
          stage.contentView = surface
          surface.attach(output.layer)
          stage.center()
          stage.orderFrontRegardless()
          window = stage
        } else {
          window = nil
        }
        defer { window?.close() }
        let surfaceName = windowed ? "window" : "offscreen"
        if !windowed { host.addSublayer(output.layer) }
      #else
        let surfaceName = "offscreen"
        host.addSublayer(output.layer)
      #endif
      defer { output.layer.removeFromSuperlayer() }
      #if os(macOS)
        let counters = ProcessCounters()
      #endif
      let cpuStart = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
      let start = process.systemUptime
      #if os(tvOS)
        // Renderer counters can stay clean while the clock is held. Log
        // transitions separately so startup and later stalls are visible.
        let events = player.events()
        let trace = Task { @MainActor in
          for await event in events {
            if case .state(let state) = event.kind {
              print(
                "XVP CLOCK wall=\(process.systemUptime - start) position=\(event.position) state=\(state)"
              )
            }
          }
        }
        defer { trace.cancel() }
      #endif
      print(
        "XVP 4K60 host=\(PlaybackProbe.host) decoder=\(decoder) open=\(start - opening)s "
          + "requestedHardware=\(options.hardware) \(surfaceName), "
          + "CPU 100% = one core. Screen output and electrical power are unverified."
      )
      player.play()
      var elapsed = 0.0
      var nextReport = 1.0
      var maxSkew = 0.0
      while elapsed < Double(seconds) {
        try await Task.sleep(for: .milliseconds(250))
        #if os(macOS)
          if let window {
            try #require(
              window.isVisible && window.occlusionState.contains(.visible),
              "The 4K60 window must stay visible")
            try #require(output.layer.superlayer === window.contentView?.layer)
            try #require(!output.layer.bounds.isEmpty)
          }
        #endif
        elapsed = process.systemUptime - start
        let position = output.position
        try #require(elapsed.isFinite && elapsed > 0 && position.isFinite)
        // Submitted ends can differ by up to the renderer lookahead.
        maxSkew = max(maxSkew, abs(video.end - audio.end))
        let finished = elapsed >= Double(seconds)
        guard elapsed >= nextReport || finished || player.state == .failed else { continue }
        nextReport = (elapsed / 5).rounded(.down) * 5 + 5
        let stats = try #require(await player.statistics())
        let cpuNs = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID) - cpuStart
        let cpu = String(format: "%.1f%%", Double(cpuNs) / 1e7 / elapsed)
        let bytes = footprint().map(String.init) ?? "unavailable"
        func metric(_ value: Int?) -> String { value.map(String.init) ?? "unavailable" }
        #if os(macOS)
          let usage = ProcessCounters.report(since: counters)
        #else
          let usage = ""
        #endif
        print(
          "XVP 4K60 wall=\(elapsed) clock=\(position) state=\(player.state) "
            + "video=\(video.count) VT=\(toolbox) CPUframes=\(video.count - toolbox) "
            + "PCM=\(audio.count) ends=\(video.end)/\(audio.end) maxSkew=\(maxSkew) "
            + "errors=\(video.errors)/\(audio.errors) renderer=\(metric(stats.videoFrames)) "
            + "dropped=\(metric(stats.droppedFrames)) corrupted=\(metric(stats.corruptedFrames)) "
            + "processCPU=\(cpu) footprint=\(bytes) thermal=\(process.thermalState.rawValue)\(usage)"
        )
        try #require(player.software === output && stats.output == .sampleBuffers)
        try #require(player.state != .failed && stats.reconnectAttempts == 0)
        if let pinned {
          try #require(toolbox == (pinned ? video.count : 0), "Unexpected decoder for \(decoder)")
        }
        guard finished else { continue }
        // Allow 5% clock loss and at most 1% reported renderer drops.
        #expect(position >= elapsed * 0.95 && position <= elapsed + 0.1)
        #expect(video.count == output.videoFrames && audio.count == output.audioBuffers)
        #expect(video.errors == 0 && audio.errors == 0)
        #expect(video.end >= position - 0.05 && audio.end >= position - 0.05)
        #expect(maxSkew < 0.5)
        #expect(Double(video.count) >= position * 60 - 3)
        if let total = stats.videoFrames { #expect(Double(total) >= position * 60 - 30) }
        if let drops = stats.droppedFrames {
          #expect(drops >= 0 && drops <= (stats.videoFrames ?? video.count) / 100)
        }
        if let bad = stats.corruptedFrames { #expect(bad == 0) }
      }
    }
  }
#endif
