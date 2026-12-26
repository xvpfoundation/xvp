#if DEBUG && os(macOS)
  import Darwin
  import Foundation
  import Testing
  import XVPBridge

  @testable import XVP

  extension CodecTests {
    private func descriptorCount() throws -> Int {
      // The zero-length query is a capacity estimate. Count only complete
      // records actually returned and reject a truncated observation.
      var buffer = [proc_fdinfo](repeating: .init(), count: 4096)
      let size = MemoryLayout<proc_fdinfo>.stride
      let copied = buffer.withUnsafeMutableBytes {
        Int(proc_pidinfo(getpid(), PROC_PIDLISTFDS, 0, $0.baseAddress, Int32($0.count)))
      }
      try #require(copied > 0 && copied < buffer.count * size && copied.isMultiple(of: size))
      return copied / size
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MACOS_RETIREMENT"] == "1"))
    func repeatedMacRetirement() async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var seen = Set<UInt64>()
      var baseline: UInt64 = 0
      var descriptors = 0
      for batch in 0...32 {
        var workers: [UInt64] = []
        for i in 0..<4 {
          var options = XVPOptions()
          options.hardware = (batch + i).isMultiple(of: 2)
          try await player.open(clip, autoplay: true, decoding: .software, options: options)
          let output = try #require(player.software)
          let id = output.worker
          try #require(id != 0 && seen.insert(id).inserted)
          workers.append(id)
          try await wait(player, timeout: .seconds(2)) {
            player.progress.videoFrames >= 2 && player.progress.audioBuffers >= 2
              && player.currentTime > 0.05
          }
          try #require(player.progress.usesVideoToolbox == options.hardware)
          player.pause()
          let target = Double(i + 1) / 2
          try await player.seek(to: target)
          try #require(abs(player.currentTime - target) < 0.1 && output.worker == id)
          try #require(player.state == .paused && player.reconnectAttempts == 0)
        }
        try await player.shutdown(timeout: .seconds(2))
        try #require(workers.allSatisfy { xvp_apple_v1_finished($0) != 0 })
        try await Task.sleep(for: .milliseconds(100))
        let bytes = try #require(footprint())
        let fds = try descriptorCount()
        if batch == 0 {
          baseline = bytes
          descriptors = fds
        }
        print("XVP RETIRED batch=\(batch) workers=\(seen.count) bytes=\(bytes) descriptors=\(fds)")
        try #require(bytes <= baseline + 64 * 1024 * 1024)
        #expect(fds <= descriptors + 4)
      }
      #expect(seen.count == 132)
    }
  }
#endif
