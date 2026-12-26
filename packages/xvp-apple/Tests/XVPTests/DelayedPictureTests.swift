#if os(iOS) || os(macOS)
  import AVFoundation
  import Testing

  @testable import XVP

  extension CodecTests {
    @available(iOS 18, macOS 15, *)
    func delayedPictureClip() async throws -> URL {
      // Make real PCM arrive first. Delay the video beyond renderer lookahead
      // so this ordering doesn't depend on a busy machine or codec threads.
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let asset = AVURLAsset(url: clip)
      let result = AVMutableComposition()
      for type in [AVMediaType.audio, .video] {
        let track = try #require(try await asset.loadTracks(withMediaType: type).first)
        let dest = try #require(
          result.addMutableTrack(
            withMediaType: type, preferredTrackID: kCMPersistentTrackID_Invalid))
        let range = CMTimeRange(start: .zero, duration: CMTime(value: 2, timescale: 1))
        try dest.insertTimeRange(
          range, of: track, at: type == .audio ? .zero : CMTime(value: 1, timescale: 1))
      }
      let url = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".mp4")
      let exporter = try #require(
        AVAssetExportSession(asset: result, presetName: AVAssetExportPresetPassthrough))
      do {
        try await exporter.export(to: url, as: .mp4)
        return url
      } catch {
        try? FileManager.default.removeItem(at: url)
        throw error
      }
    }

    #if os(iOS)
      enum PlaybackIntent: CaseIterable {
        case paused, playing, interrupted, pausedDuringInterruption
      }

      @available(iOS 18, *)
      @Test(arguments: PlaybackIntent.allCases, [-4, -6])
      func failureAfterAudioBeforeFirstPicture(intent: PlaybackIntent, code: Int) async throws {
        let url = try await delayedPictureClip()
        defer { try? FileManager.default.removeItem(at: url) }
        let player = XVPPlayer()
        defer { player.close() }
        player.isMuted = true
        let events = player.events()
        try await player.open(url, autoplay: intent != .paused, decoding: .software)
        let first = try #require(player.software)
        let id = try #require(player.connection)
        try #require(first.audioBuffers > 0 && first.videoFrames == 0)
        try #require(player.options.hardware)
        if intent == .interrupted || intent == .pausedDuringInterruption {
          player.interruption(began: true, resume: false)
        }
        // Inject the same failures the worker and renderer send to the pump.
        player.sampleFailed(code, output: first, connection: id)
        let retry = try #require(player.software)
        try #require(first !== retry)
        let newID = try #require(player.connection)
        try #require(newID != id)
        player.sampleFailed(code, output: first, connection: newID)
        player.sampleFailed(code, output: retry, connection: id)
        try await wait(player) { retry.audioBuffers > 0 }
        #expect(!player.options.hardware)
        #expect(player.wantsPlayback == (intent == .playing))
        if intent == .pausedDuringInterruption { player.pause() }
        if intent == .interrupted || intent == .pausedDuringInterruption {
          player.interruption(began: false, resume: true)
        }
        let resumes = intent == .playing || intent == .interrupted
        #expect(player.wantsPlayback == resumes)
        if !resumes {
          #expect(player.state == .paused)
          player.play()
        }
        try await wait(player) { player.currentTime > 1.1 && player.progress.videoFrames > 0 }
        #expect(!player.progress.usesVideoToolbox)
        #expect(retry.audio?.isMuted == true)
        #expect(player.reconnectAttempts == 0)
        let report = try #require(player.playbackReport())
        #expect(report.components(separatedBy: "\"switch\"").count == 2)
        try await player.shutdown(timeout: .seconds(3))
        var fallbacks = 0
        for await event in events {
          if event.kind == .fallback { fallbacks += 1 }
          if case .finished = event.kind { break }
        }
        #expect(fallbacks == 1)
      }
    #endif
  }
#endif
