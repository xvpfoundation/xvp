#if (DEBUG && os(macOS)) || targetEnvironment(simulator)
  import AVFoundation
  import Testing
  import os

  @testable import XVP

  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_LIMITS"] != nil))
    func resolutionLimit() async throws {
      let path = try #require(ProcessInfo.processInfo.environment["XVP_LIMITS"])
      let folder = URL(fileURLWithPath: path, isDirectory: true)
      var options = XVPOptions()
      options.hardware = false
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      for suffix in ["mkv", "mp4"] {
        let control = folder.appending(path: "4096x2304." + suffix)
        let result = try await XVPMedia.decodeSamples(control, options: options) { sample in
          guard case .video(let frame, false) = sample else { throw XVPError.invalidSource }
          let pixels = try #require(frame.imageBuffer)
          try #require(CVPixelBufferGetWidth(pixels) == 4096)
          try #require(CVPixelBufferGetHeight(pixels) == 2304)
          return true
        }
        try #require(result.reachedEnd && result.videoFrames == 2)
        for size in ["4098x2304", "7680x4320"] {
          let input = folder.appending(path: size + "." + suffix)
          try #require(FileManager.default.fileExists(atPath: input.path))
          let calls = OSAllocatedUnfairLock(initialState: 0)
          let before = try #require(footprint())
          var peak = before
          let monitor = Task { @MainActor in
            while !Task.isCancelled {
              peak = max(peak, footprint() ?? 0)
              try await Task.sleep(for: .milliseconds(5))
            }
          }
          defer { monitor.cancel() }
          let start = ContinuousClock.now
          for _ in 0..<3 {
            await #expect(throws: XVPError.self) {
              try await XVPMedia.decodeSamples(input, options: options) { _ in
                calls.withLock { $0 += 1 }
                return false
              }
            }
            await #expect(throws: XVPError.self) {
              try await player.open(input, decoding: .software, options: options)
            }
            #expect(player.state == .failed && player.progress.videoFrames == 0)
            try await player.shutdown(timeout: .seconds(2))
          }
          monitor.cancel()
          let elapsed = start.duration(to: .now)
          let after = try #require(footprint())
          print(
            "XVP LIMIT \(input.lastPathComponent) before=\(before) sampledPeak=\(peak) after=\(after) duration=\(elapsed)"
          )
          #expect(elapsed < .seconds(6))
          #expect(calls.withLock { $0 } == 0)
          #expect(max(peak, after) - before < 96 * 1024 * 1024)
        }
        // A rejected track must not consume the next decoder slot.
        try await player.open(control, decoding: .software, options: options)
        try await wait(player) { player.progress.videoFrames > 0 }
        try await player.shutdown(timeout: .seconds(2))
      }
    }
  }
#endif
