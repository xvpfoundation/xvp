#if targetEnvironment(simulator) || os(macOS)
  import Foundation
  import Testing
  import os

  @testable import XVP

  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func bearerPlayback() async throws {
      let url = try labURL("/network/private.mp4")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.headers["aUthOrization"] = "Bearer expired"
      let calls = OSAllocatedUnfairLock(initialState: 0)
      try await player.open(
        url, options: options,
        renewingBearer: {
          calls.withLock { $0 += 1 }
          return "fixture"
        })
      #expect(player.usesSoftwareDecoding && player.state == .paused)
      try await player.seek(to: 1.2)
      player.play()
      try await wait(player) {
        player.currentTime > 1.4 && player.progress.videoFrames > 0
          && player.progress.audioBuffers > 0
      }
      #expect(player.reconnectAttempts == 0)
      #expect(calls.withLock { $0 } == 1)
      #expect(player.options.headers == options.headers)
      let report = try #require(player.playbackReport())
      #expect(!report.contains("fixture") && !report.contains("expired"))
      try await player.shutdown(timeout: .seconds(2))
      await #expect(throws: XVPError.playbackFailed(code: 401)) {
        try await player.open(url, decoding: .software)
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func rejectRepeatedBearerChallenge() async throws {
      let url = try labURL("/network/private.mp4")
      let player = XVPPlayer()
      defer { player.close() }
      for value in ["incorrect", "bad\r\nX-Test: field", "", String(repeating: "a", count: 4097)] {
        let calls = OSAllocatedUnfairLock(initialState: 0)
        await #expect(throws: XVPError.playbackFailed(code: 401)) {
          try await player.open(
            url,
            renewingBearer: {
              calls.withLock { $0 += 1 }
              return value
            })
        }
        #expect(calls.withLock { $0 } == 1)
      }
      for invalid in ["http://example.invalid/media.mp4", "https://example.invalid/a.m3u8"] {
        let input = try #require(URL(string: invalid))
        await #expect(throws: XVPError.invalidSource) {
          try await player.open(
            input,
            renewingBearer: {
              Issue.record("Unexpected challenge")
              return ""
            })
        }
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func retireDuringBearerRefresh() async throws {
      let url = try labURL("/network/private.mp4")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let called = OSAllocatedUnfairLock(initialState: false)
      let opening = Task {
        try await player.open(
          url,
          renewingBearer: {
            called.withLock { $0 = true }
            try? await Task.sleep(for: .seconds(20))
            return "fixture"
          })
      }
      try await wait(player) { called.withLock { $0 } }
      try await player.shutdown(timeout: .seconds(2))
      await #expect(throws: CancellationError.self) { try await opening.value }
      await #expect(throws: XVPError.playbackFailed(code: 401)) {
        try await player.open(url, decoding: .software)
      }
    }
  }
#endif
