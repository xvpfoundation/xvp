#if DEBUG && ((os(iOS) && targetEnvironment(simulator)) || os(macOS))
  import AVFoundation
  import Testing

  @testable import XVP

  // Clear fixtures only. A license exchange would be an unexpected failure.
  private final class TestKeyDelegate: NSObject, AVContentKeySessionDelegate {
    func contentKeySession(
      _ session: AVContentKeySession, didProvide keyRequest: AVContentKeyRequest
    ) {
      Issue.record("Unexpected content key request for clear media")
      keyRequest.processContentKeyResponseError(XVPError.invalidSource)
    }
  }

  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func managedAssetPlayback() async throws {
      try await checkManagedAsset(labURL("/media/adaptive.m3u8"))
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func managedFilePlayback() async throws {
      try await checkManagedAsset(
        #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4")))
    }

    private func checkManagedAsset(_ url: URL) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let stream = try labURL("/media/fragmented.m3u8")
      let keys = AVContentKeySession(keySystem: .clearKey)
      let provider = TestKeyDelegate()
      defer { withExtendedLifetime(provider) {} }
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let local = AVURLAsset(url: url)
      let remote = AVURLAsset(url: stream)
      await #expect(throws: XVPError.invalidSource) {
        try await player.openManagedAsset(local, using: keys)
      }
      keys.setDelegate(provider, queue: .main)
      keys.addContentKeyRecipient(local)
      keys.addContentKeyRecipient(remote)
      print("XVP MANAGED first file=\(url.isFileURL)")
      var retired = 0
      try await player.openManagedAsset(local, using: keys, autoplay: true) { retired += 1 }
      try await wait(player) { player.currentTime > 0.4 }
      player.pause()
      try await player.seek(to: 1.25)
      #expect(player.output.currentItem?.asset === local && player.software == nil)
      #expect(player.state == .paused && abs(player.currentTime - 1.25) < 0.01)
      #expect(!player.isOutputObscured && !player.canStepForward && !player.canStepBackward)
      #expect(await player.snapshot() == nil)
      #expect(try await player.scrubPreview(at: 1.25) == nil)
      #expect(player.previewWorker == 0 && player.snapshotFile == nil)
      await #expect(throws: XVPError.invalidSource) {
        try await player.openManagedAsset(AVURLAsset(url: url), using: keys)
      }
      #expect(player.output.currentItem?.asset === local)
      print("XVP MANAGED remote")
      try await player.openManagedAsset(remote, using: keys, autoplay: true) { retired += 1 }
      #expect(retired == 1)
      try await wait(player) { player.currentTime > 0.4 }
      let first = try #require(player.output.currentItem)
      #expect(first.asset === remote && player.software == nil)
      let failure = NSError(domain: NSURLErrorDomain, code: NSURLErrorNetworkConnectionLost)
      NotificationCenter.default.post(
        name: AVPlayerItem.failedToPlayToEndTimeNotification,
        object: first, userInfo: [AVPlayerItemFailedToPlayToEndTimeErrorKey: failure])
      try await wait(player) { player.state == .reconnecting }
      try await player.seek(to: 3.25)
      try await wait(player) { player.state == .playing && player.currentTime > 3.4 }
      #expect(player.output.currentItem !== first && player.output.currentItem?.asset === remote)
      #expect(retired == 1 && player.software == nil && player.reconnectAttempts == 1)
      print(
        "XVP MANAGED recipients=\(keys.contentKeyRecipients.count) resumed=\(player.currentTime) retries=\(player.reconnectAttempts)"
      )
      try await player.open(clip, decoding: .software)
      #expect(player.managedAsset == nil && !player.isOutputObscured)
      #expect(await player.snapshot() != nil)
      try await player.shutdown(timeout: .seconds(2))
      #expect(retired == 2 && keys.contentKeyRecipients.count == 2)
      keys.removeContentKeyRecipient(remote)
      keys.removeContentKeyRecipient(local)
      keys.expire()
    }
  }
#endif
