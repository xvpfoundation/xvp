import AVFoundation
import CryptoKit
import Testing

@testable import XVP

#if targetEnvironment(simulator) || os(macOS) || os(tvOS)
  // Run in the serialized codec suite so only one test drives the audio route.
  extension CodecTests {
    @Test func hlsHandoffPreservesReaderRequirements() async throws {
      let list = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".m3u")
      defer { try? FileManager.default.removeItem(at: list) }
      let player = XVPPlayer()
      defer { player.close() }
      let channel = "http://127.0.0.1:1/stream.m3u8"
      for (body, expected) in [
        ("#EXTM3U\n#EXT-X-TARGETDURATION:6\n#EXT-X-ENDLIST\n", list.absoluteString),
        ("#EXTM3U\n\(channel)\n", channel),
      ] {
        try body.write(to: list, atomically: true, encoding: .utf8)
        var supported = XVPOptions()
        supported.maximumBitrate = 1_000_000
        let link = try await XVPMedia.probe(list, options: supported) { @Sendable in
          $0.absoluteString
        }
        #expect(link == expected)
        var options = XVPOptions()
        options.audioTrack = 1
        await #expect(throws: XVPError.playbackFailed(code: -1)) {
          try await player.open(list, options: options)
        }
        #expect(player.output.currentItem == nil)
        let mix = try XVPAudioMix(dialogueDB: 4)
        for configure: (inout XVPOptions) -> Void in [
          { $0.fieldProcessing = .filmTop },
          { $0.toneMapToSDR = true }, { $0.dashEvents = true },
          { $0.pitchSemitones = 1 }, { $0.videoTrack = 0 }, { $0.audioMix = mix },
          { $0.mode = .progressive }, { $0.audioDelay = 0.1 }, { $0.surround = true },
          { $0.subtitleTrack = 0 }, { $0.requestTimeoutMs = 500 }, { $0.videoBitrate = 10 },
          { $0.audioLanguage = "en" }, { $0.headers = ["X-Test": "fixture"] },
        ] {
          var settings = XVPOptions()
          configure(&settings)
          #expect(settings.requiresReader)
          await #expect(throws: XVPError.playbackFailed(code: -1)) {
            _ = try await XVPMedia.probe(list, options: settings) { @Sendable in $0.absoluteString }
          }
        }
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func requestPolicy() async throws {
      let base = try labURL("/network/")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(base.appending(path: "chunked.mp4"), decoding: .software)
      #expect(!player.isLive)
      #expect(player.duration != nil)
      try await player.seek(to: 1)
      let secure = base.appending(path: "private.mp4")
      await #expect(throws: XVPError.playbackFailed(code: 401)) {
        try await player.open(secure, decoding: .software)
      }
      var options = XVPOptions()
      options.headers["Authorization"] = "Bearer fixture"
      try await player.open(secure, options: options)
      try await player.seek(to: 1.2)
      #expect(!player.isLive)

      // A local channel list must never forward its credentials to a web origin.
      let list = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString + ".m3u")
      defer { try? FileManager.default.removeItem(at: list) }
      try "#EXTM3U\n\(secure.absoluteString)\n".write(to: list, atomically: true, encoding: .utf8)
      await #expect(throws: XVPError.playbackFailed(code: 401)) {
        try await player.open(list, options: options)
      }
      let master = base.deletingLastPathComponent().appending(path: "master.m3u8")
      await #expect(throws: XVPError.invalidSource) {
        try await player.open(master, options: options)
      }

      // The same TS data is also a finite, non-seekable progressive input.
      options.headers = [:]
      options.mode = .progressive
      let segment = base.deletingLastPathComponent().appending(path: "vod0.ts")
      try await player.open(segment, autoplay: true, options: options)
      try await wait(player) { player.currentTime > 0.15 }
      #expect(!player.isLive)
      #expect(player.seekableRange == nil)
      await #expect(throws: XVPError.seekUnavailable) { try await player.seek(to: 0.5) }
      try await wait(player) { player.state == .ended }
      #expect(player.reconnectAttempts == 0)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func rangeRecovery() async throws {
      let base = try labURL("/network/")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(base.appending(path: "resume.mp4"), decoding: .software)
      try await player.seek(to: 4)
      #expect(abs(player.currentTime - 4) < 0.1)
      await #expect(throws: XVPError.playbackFailed(code: -1)) {
        try await player.open(base.appending(path: "mutated.mp4"), decoding: .software)
      }
      var options = XVPOptions()
      options.requestTimeoutMs = 200
      await #expect(throws: XVPError.playbackFailed(code: -2)) {
        try await player.open(base.appending(path: "timeout.mp4"), options: options)
      }
      try await player.shutdown()
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func liveAudioTiming() async throws {
      let url = try labURL("/channel.ts")
      let player = XVPPlayer()
      defer { player.close() }
      player.isMuted = true
      try await player.open(url, autoplay: true)
      try await wait(player) { player.state == .playing && player.currentTime > 0.4 }
      let worker = try #require(player.software?.worker)
      await #expect(throws: XVPError.seekUnavailable) { try await player.stepForward() }
      await #expect(throws: XVPError.seekUnavailable) { try await player.stepBackward() }
      #expect(player.wantsPlayback)
      let baseline =
        try #require(player.progress.audioPresentationTime)
        - (try #require(player.progress.audioTimestamp))
      for delay in [0.1, -0.1, 0] {
        try await player.setAudioDelay(delay)
        try await wait(player) {
          guard let time = player.progress.audioPresentationTime,
            let raw = player.progress.audioTimestamp
          else { return false }
          return abs(time - raw - baseline - delay) < 0.0001
        }
        #expect(player.software?.worker == worker)
        #expect(player.reconnectAttempts == 0)
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func highRateMultiplexedBroadcast() async throws {
      let url = try labURL("/network/multiplex.ts")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = true
      try await player.open(url, autoplay: true, options: options)
      let surface = try #require(player.software?.layer)
      let host = CALayer()
      host.addSublayer(surface)
      defer { surface.removeFromSuperlayer() }
      try await wait(player) { player.state == .playing && player.currentTime > 0.3 }
      #expect(player.media?.tracks.filter { $0.kind == .audio }.count == 5)
      let start = ContinuousClock.now
      var lead = [Double]()
      func diagnostics() -> Comment {
        let progress = player.progress
        let clock = player.software?.position ?? .nan
        let audioTime = progress.audioPresentationTime ?? .nan
        // The fixture uses zero audio delay. Both raw timestamps share the
        // same origin, so this also locates the last picture on the clock.
        let skew = (progress.audioTimestamp ?? .nan) - (progress.videoTimestamp ?? .nan)
        return """
          Live 1080p60 state=\(player.state) reconnects=\(player.reconnectAttempts)
          playhead=\(player.currentTime) (goal >7s) elapsed=\(start.duration(to: .now)) (limit <7.4s)
          clock=\(clock) rate=\(player.playbackRate) buffered=\(player.bufferedRanges)
          VideoToolbox=\(progress.usesVideoToolbox) frames=\(progress.videoFrames) audio=\(progress.audioBuffers)
          last submitted PTS minus clock (s) video=\(audioTime - skew - clock) audio=\(audioTime - clock)
          audio lead (s) last=\(skew) median=\(lead.isEmpty ? .nan : lead.sorted()[lead.count / 2]) (goal >0.05s)
          """
      }
      do {
        try await wait(player, timeout: .seconds(10)) {
          if let video = player.progress.videoTimestamp, let audio = player.progress.audioTimestamp
          {
            lead.append(audio - video)
          }
          return player.currentTime > 7 || player.state != .playing
        }
      } catch {
        print(diagnostics().rawValue)
        throw error
      }
      try #require(player.currentTime > 7, diagnostics())
      #expect(start.duration(to: .now) < .milliseconds(7400), diagnostics())
      try #require(!lead.isEmpty, diagnostics())
      #expect(lead.sorted()[lead.count / 2] > 0.05, diagnostics())
      #expect(player.progress.videoFrames >= 410, diagnostics())
      #expect(player.reconnectAttempts == 0, diagnostics())
      player.pause()
      let paused = player.currentTime
      try await Task.sleep(for: .milliseconds(200))
      #expect(player.currentTime == paused)
      player.play()
      try await wait(player) { player.currentTime > paused + 0.25 }
      try await player.shutdown()
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func liveJitterAndRefill() async throws {
      let url = try labURL("/network/jitter.ts")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.hardware = true
      try await player.open(url, autoplay: true, options: options)
      try await wait(player) { player.state == .playing }
      let start = ContinuousClock.now
      try await wait(player) { player.currentTime > 5 || player.state != .playing }
      try #require(player.currentTime > 5)
      #expect(start.duration(to: .now) < .milliseconds(5500))
      try await wait(player) { player.state == .buffering }
      let held = player.currentTime
      #expect(held > 5 && held < 6.2)
      try await Task.sleep(for: .milliseconds(250))
      #expect(abs(player.currentTime - held) < 0.05)
      try await wait(player) { player.state == .playing && player.currentTime > held + 0.35 }
      #expect(player.currentTime < held + 0.65)
      #expect(player.reconnectAttempts == 0)
      #expect(player.progress.videoFrames > 140)
      #expect(player.progress.audioBuffers > 250)
      try await player.shutdown()
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func twoDropsAdvanceBothTracks() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let start = Int(Date.now.timeIntervalSince1970 * 1000)
      let url = try labURL("/network/rejoin.ts?start=\(start)")
      try await player.open(url, autoplay: true)
      let surface = player.software?.layer
      let picture = try #require(player.samplePicture)
      if let controller = picture.controller {
        #expect(controller.requiresLinearPlayback)
        #expect(
          picture.pictureInPictureControllerTimeRangeForPlayback(controller).duration
            == .positiveInfinity)
      } else {
        picture.toggle()
        #expect(picture.failure != nil)
      }
      var previousVideo = -Double.infinity
      var previousAudio = -Double.infinity
      for attempt in 0...2 {
        if attempt > 0 {
          try await wait(player) { player.state == .reconnecting }
          #expect(player.samplePicture === picture)
          #expect(player.software?.layer === surface)
          if attempt == 1 {
            player.pause()
            #expect(player.state == .paused)
            #expect(player.samplePicture === picture)
            #expect(player.seekableRange == nil)
            #expect(player.media == nil)
            await #expect(throws: XVPError.self) { try await player.select(.subtitle, id: nil) }
            player.play()
          }
        }
        try await wait(player, timeout: .seconds(10)) {
          player.state == .playing && player.reconnectAttempts == attempt
            && player.currentTime > 0.2 && player.progress.videoFrames > 3
            && player.progress.audioBuffers > 3
        }
        let video = try #require(player.progress.videoTimestamp)
        let audio = try #require(player.progress.audioTimestamp)
        #expect(video > previousVideo + 1)
        #expect(audio > previousAudio + 1)
        #expect(abs(video - audio) < 0.3)
        #expect(player.software?.layer === surface)
        #expect(player.samplePicture === picture)
        previousVideo = video
        previousAudio = audio
      }
      let text = try #require(player.playbackReport())
      #expect(!text.contains("rejoin") && !text.contains(String(start)))
      let report = try #require(
        try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any])
      #expect(report["stalls"] as? Int == 2)
      #expect((report["stalledMs"] as? Int ?? 0) > 0)
      try await wait(player) { player.currentTime > 2.1 }
      #expect(player.reconnectAttempts == 2)
      try await player.shutdown()
      #expect(picture.player == nil)
      #expect(player.pictureInPictureController == nil)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func adaptiveQuality() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let base = try labURL("/media/")
      try await player.open(base.appending(path: "slow.mpd"), autoplay: true)
      #expect(player.media?.dash?.levels.map(\.bitrate) == [120000, 600000])
      #expect(player.media?.dash?.audioLanguages == ["eng", "fra"])
      #expect(player.media?.dash?.videoBitrate == 120000)
      try await wait(player) { player.media?.dash?.videoBitrate == 600000 }
      #expect(player.media?.tracks.first { $0.kind == .video }?.width == 480)
      try await wait(player) { player.media?.dash?.videoBitrate == 120000 }
      #expect(player.media?.tracks.first { $0.kind == .video }?.width == 256)
      try await wait(player) { player.state == .ended }
      #expect(player.progress.videoFrames == 144)
      #expect(player.progress.audioBuffers > 275)
      #expect((player.progress.videoTimestamp ?? 0) > 5.9)
      #expect((player.progress.audioTimestamp ?? 0) > 5.9)
      #expect(player.reconnectAttempts == 0)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func dashSelectionAndRecovery() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let base = try labURL("/media/")
      var capped = XVPOptions()
      capped.maximumBitrate = 200000
      let url = base.appending(path: "ladder.mpd")
      let limited = try await XVPMedia.inspect(url, options: capped)
      #expect(limited.dash?.levels.map(\.bitrate) == [120000])
      try await player.open(url)
      try await player.seek(to: 2.4)
      try await player.selectDASH(videoBitrate: 600000, audioLanguage: "fra")
      #expect(player.media?.dash?.videoBitrate == 600000)
      #expect(player.media?.dash?.audioLanguage == "fra")
      #expect(abs(player.currentTime - 2.4) < 0.1)
      await #expect(throws: XVPError.invalidSource) {
        try await player.selectDASH(videoBitrate: 1, audioLanguage: "fra")
      }
      try await player.open(base.appending(path: "fail.mpd"), autoplay: true)
      player.setRate(2)
      try await wait(player) { player.state == .ended }
      #expect(player.progress.videoFrames == 144)
      #expect(player.progress.audioBuffers > 275)
      #expect(player.reconnectAttempts == 0)
      #expect(player.media?.dash?.videoBitrate == 120000)
      #expect(player.media?.dash?.recoveries == 1)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func dashPeriodPreferences() async throws {
      let base = try labURL("/media/")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.videoBitrate = 600000
      options.audioLanguage = "fra"
      await #expect(throws: XVPError.playbackFailed(code: 401)) {
        try await player.open(base.appending(path: "expired.mpd"), options: options)
      }
      try await player.open(base.appending(path: "changed.mpd"), options: options)
      #expect(player.media?.dash?.videoBitrate == 600000)
      try await player.seek(to: 5.1)
      player.play()
      try await wait(player) { player.currentTime > 6.5 }
      #expect(player.media?.dash?.videoBitrate == 120000)
      #expect(player.media?.dash?.audioLanguage == "fra")
      #expect(player.media?.dash?.levels.count == 1)
      #expect(player.options.videoBitrate == 600000)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func adaptiveTimelines() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let base = try labURL("/media/")
      try await player.open(base.appending(path: "periods.mpd"), autoplay: true)
      #expect(player.duration == 4)
      try await wait(player) { player.currentTime > 2.3 }
      try await player.seek(to: 3)
      try await wait(player) { player.currentTime > 3.2 }
      let expand = Int(Date.now.timeIntervalSince1970 * 1000) + 1000
      let live = base.appending(path: "rolling.mpd").appending(queryItems: [
        URLQueryItem(name: "expand", value: String(expand))
      ])
      try await player.open(live, autoplay: true)
      #expect(player.isLive)
      try await wait(player) { player.currentTime > 3 }
      #expect(player.reconnectAttempts == 0)
      #expect((player.software?.videoFrames ?? 0) > 50)
      #expect((player.software?.audioBuffers ?? 0) > 95)
      // The first MPD has four seconds of video but just 1.92 s of audio.
      // Playing video alone cannot satisfy this check at the 3 s playhead.
      let sound = try #require(player.progress.audioPresentationTime)
      #expect(sound > 2.9)
      #expect(sound >= player.currentTime - 0.1)
      #expect((player.seekableRange?.upperBound ?? 0) > 5.8)
    }

    @Test(
      .enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"),
      arguments: [0.0, 0.2], [5.9, 6.0])
    func dashBecomesStaticWithoutMoreFragments(audioDelay: Double, declared: Double) async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let finish = Int(Date.now.timeIntervalSince1970 * 1000) + 1500
      let url = try labURL("/media/rolling.mpd?finish=\(finish)&declared=\(declared)")
      // Positive offset keeps a trailing AAC packet beyond the common edge.
      var options = XVPOptions()
      options.audioDelay = audioDelay
      try await player.open(url, autoplay: true, options: options)
      #expect(player.isLive)
      try await wait(player, timeout: .seconds(12)) { player.state == .ended }
      #expect(!player.isLive)
      #expect(player.media?.live == false)
      #expect(player.media?.dash != nil)
      #expect(player.media?.tracks.contains { $0.kind == .video } == true)
      #expect(player.media?.tracks.contains { $0.kind == .audio } == true)
      #expect(player.media?.dash?.seekableRange == nil)
      #expect(player.duration == declared)
      #expect(player.media?.duration == declared)
      #expect(player.reconnectAttempts == 0)
      #expect(player.progress.videoFrames == 144)
      #expect(player.progress.audioBuffers > 275)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func delayedHLS() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      #expect(!player.setLiveTarget(1))
      try await player.open(labURL("/live.m3u8"))
      try await wait(player) { player.isLive && player.seekableRange != nil }
      let range = try #require(player.seekableRange)
      print("XVP LIVE window=\(range) opening=\(player.currentTime)")
      let delay = range.upperBound - range.lowerBound - 1
      try #require(delay > 2)
      try await player.goLive(behind: delay)
      #expect(player.state == .paused)
      #expect(abs(player.currentTime - range.lowerBound - 1) < 0.1)
      #expect(player.setLiveTarget(1))
      for invalid in [Double.nan, .infinity, -1, 0, 1000] {
        #expect(!player.setLiveTarget(invalid))
        #expect(player.liveTarget == 1)
      }
      try await Task.sleep(for: .milliseconds(300))
      #expect(player.liveTarget == 1)
      let start = player.currentTime
      player.play()
      defer {
        print(
          "XVP LIVE position=\(player.currentTime) rate=\(player.playbackRate) "
            + "target=\(String(describing: player.liveTarget)) buffered=\(player.bufferedRanges)")
      }
      try await wait(player) { player.playbackRate == 1.05 }
      #expect(player.preferredRate == 1)
      #expect(player.currentTime > start + 0.8)
      print("XVP LIVE accelerated=\(player.playbackRate) position=\(player.currentTime)")
      #expect(player.setLiveTarget(nil))
      #expect(player.playbackRate == 1)
      #expect(player.setLiveTarget(1))
      player.pause()
      #expect(player.liveTarget == nil)
      #expect(player.playbackRate == 0)
      #expect(player.setLiveTarget(1))
      try await player.goLive(behind: 2)
      #expect(player.liveTarget == nil)
      #expect(player.setLiveTarget(1))
      #expect(player.setRate(0.75))
      #expect(player.liveTarget == nil)
      #expect(!player.setLiveTarget(1))
      #expect(player.reconnectAttempts == 0)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func delayedDASHJoin() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      let epoch = Int(Date.now.timeIntervalSince1970 * 1000)
      let url = try labURL("/media/dvr.mpd?epoch=\(epoch)")
      for invalid in [-1.0, 0, 12.1] {
        options.dashJoinDelay = invalid
        await #expect(throws: XVPError.playbackFailed(code: -1)) {
          try await player.open(url, options: options)
        }
      }
      options.dashJoinDelay = 9
      try await player.open(url, options: options)
      #expect(player.state == .paused && player.isLive)
      #expect(abs(player.currentTime - 63) < 0.1)
      try await player.seek(to: 65.5)
      #expect(abs(player.currentTime - 65.5) < 0.1)
      try await player.goLive()
      let edge = try #require(player.seekableRange).upperBound
      #expect(abs(player.currentTime - (edge - 9)) < 0.1)
      #expect(player.state == .paused)
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func slidingDASH() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let epoch = Int(Date.now.timeIntervalSince1970 * 1000)
      let url = try labURL("/media/dvr.mpd?epoch=\(epoch)")
      try await player.open(url)
      #expect(player.isLive)
      #expect(player.duration == nil)
      let initial = try #require(player.seekableRange)
      #expect(initial.lowerBound == 60)
      #expect(abs(initial.upperBound - 72) < 0.001)
      #expect(abs(player.currentTime - 69) < 0.1)
      #expect(!player.setLiveTarget(1))
      for invalid in [Double.nan, .infinity, -1, 15] {
        await #expect(throws: XVPError.seekUnavailable) { try await player.goLive(behind: invalid) }
      }
      try await player.goLive(behind: 5.5)
      #expect(abs(player.currentTime - 66.5) < 0.1)
      #expect(player.state == .paused)
      try await player.seek(to: 0)
      #expect(abs(player.currentTime - 60) < 0.1)
      try await player.seek(to: 65.5)
      try await player.selectDASH(videoBitrate: 120000, audioLanguage: "fra")
      #expect(abs(player.currentTime - 65.5) < 0.1)
      player.play()
      try await wait(player) { player.currentTime > 66.5 }
      #expect(player.media?.dash?.audioLanguage == "fra")
      player.pause()
      try await player.goLive()
      #expect(player.state == .paused)
      #expect(abs(player.currentTime - 69) < 0.1)
      player.play()
      try await wait(player, timeout: .seconds(10)) { player.currentTime > 72.25 }
      let updated = try #require(player.seekableRange)
      #expect(updated.lowerBound == 66)
      #expect(abs(updated.upperBound - 78) < 0.001)
      #expect(player.reconnectAttempts == 0)
      #expect(player.media?.dash?.audioLanguage == "fra")
    }

    private struct Catalog: Decodable {
      struct Item: Decodable {
        let id, path, video, audio, expect: String
        let stamped: Bool
        let duration: Double?
        let container: String
        var hasVideo: Bool { video != "none" }
        var hasAudio: Bool { audio != "none" }
        var control: Bool { expect == "freeze" || expect == "mute" }
      }
      let key: String
      let cases: [Item]

      func selected(_ selection: String) throws -> [Item] {
        let ids = selection.split(separator: ",", omittingEmptySubsequences: false).map(String.init)
        let all = selection == "all"
        let items = all ? cases : cases.filter { ids.contains($0.id) }
        let names = Set(items.map(\.id))
        try #require(
          !items.isEmpty && names.count == items.count, "Missing or duplicate matrix cases")
        if !all {
          let unknown = Set(ids).subtracting(names)
          try #require(unknown.isEmpty, "Unknown XVP_MATRIX names \(unknown.sorted())")
          try #require(ids.count == items.count, "Duplicate XVP_MATRIX names")
        }
        let controls = [
          "frozen-picture": "freeze", "muted-track": "mute", "truncated": "reject",
          "garbage": "reject", "missing": "reject", "oversize": "reject",
        ]
        if all {
          let missing = Set(controls.keys).subtracting(names)
          try #require(missing.isEmpty, "Missing matrix controls \(missing.sorted())")
        }
        for item in items {
          if let expected = controls[item.id] {
            try #require(item.expect == expected, "Incorrect expectation for \(item.id)")
            if item.control {
              try #require(item.hasVideo && item.hasAudio && item.stamped, "Incomplete \(item.id)")
            }
          } else {
            try #require(
              ["play", "probe", "recover"].contains(item.expect),
              "Unknown expectation for \(item.id)")
            try #require(item.hasVideo || item.hasAudio, "No tracks declared for \(item.id)")
          }
        }
        return items
      }
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_MATRIX"] != nil))
    func codecMatrix() async throws {
      let base = try labURL("/")
      let (data, _) = try await URLSession.shared.data(from: base.appending(path: "api/cases"))
      let catalog = try JSONDecoder().decode(Catalog.self, from: data)
      let selection = ProcessInfo.processInfo.environment["XVP_MATRIX"] ?? ""
      let automatic = ProcessInfo.processInfo.environment["XVP_AUTO"] == "1"
      let items = try catalog.selected(selection)
      let mode = automatic ? "automatic" : "forced"
      let digest = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
      #if DEBUG
        let host = " host=\(PlaybackProbe.host)"
      #else
        let host = ""
      #endif
      print(
        "XVP MATRIX mode=\(mode) cases=\(items.count) key=\(catalog.key) sha256=\(digest)\(host)")
      for item in items {
        let player = XVPPlayer()
        player.isMuted = true
        defer { player.close() }
        let url = try labURL(item.path)
        var options = XVPOptions()
        #if DEBUG
          // Selecting the Rust reader alone still permits VideoToolbox.
          options.hardware = automatic
          let probe = MatrixProbe()
          probe.observe(player)
          defer { SoftwareOutput.observeSubmission = nil }
        #endif
        do {
          do {
            try await player.open(
              url, autoplay: true, decoding: automatic ? .automatic : .software, options: options)
          } catch XVPError.playbackFailed(let code) where item.expect == "reject" {
            // Only a missing file can bypass the reader's fallback on HTTP 404
            // and expose AVPlayer's platform-specific error code.
            if !automatic || item.id != "missing" {
              let expected =
                item.id == "missing" ? [404] : (item.id == "oversize" ? [-1] : [-3, -4])
              try #require(expected.contains(code), "Wrong rejection of \(item.id): \(code)")
            }
            print("XVP REJECT \(item.id) \(code)")
            continue
          }
          try #require(item.expect != "reject", "Unexpected playback of \(item.id)")
          if player.software == nil {
            try #require(
              automatic || ["HLS", "M3U"].contains(item.container),
              "Unexpected native fallback for \(item.id)")
            try await checkNative(player, item)
            print("XVP NATIVE \(item.id) enabled tracks and clock")
            guard item.control else { continue }
            // A native track list cannot distinguish either negative signal control.
            options.hardware = false
            try await player.open(url, autoplay: true, decoding: .software, options: options)
          }
          #if DEBUG
            var measurements = try await checkSamples(
              player, item, probe, forced: !options.hardware)
            if item.expect == "recover" {
              // Allow two seconds of media, five without progress, then the first backoff.
              try await wait(player, timeout: .seconds(12)) { player.reconnectAttempts > 0 }
              let rejoined = MatrixProbe()
              rejoined.observe(player)
              try await wait(player) { player.state == .playing }
              let resumed = try await checkSamples(
                player, item, rejoined, forced: !options.hardware)
              measurements += ", rejoined \(resumed)"
            }
            let result = item.control ? "CONTROL" : "SIGNAL"
            print("XVP \(result) \(item.id) \(measurements)")
          #else
            Issue.record("The renderer matrix requires a debug build")
          #endif
        } catch {
          Issue.record(
            "XVP FAIL \(item.id) \(error) at \(player.currentTime), video \(player.software?.videoFrames ?? 0) audio \(player.software?.audioBuffers ?? 0)"
          )
        }
      }
    }

    private func checkNative(_ player: XVPPlayer, _ item: Catalog.Item) async throws {
      let start = player.currentTime
      try await wait(player) {
        guard player.state == .playing, player.currentTime - start >= 0.4 else { return false }
        let types =
          player.output.currentItem?.tracks.filter(\.isEnabled).compactMap {
            $0.assetTrack?.mediaType
          } ?? []
        return (!item.hasVideo || types.contains(.video))
          && (!item.hasAudio || types.contains(.audio))
      }
    }

    #if DEBUG
      private func checkTiming(_ item: Catalog.Item, _ probe: MatrixProbe) throws {
        let markers: [Int]
        switch item.id {
        case "audio-delay":
          // The fixture offsets only the soundtrack by 650 ms.
          // Allow one AAC block for priming and Matroska timestamp rounding.
          let video = try #require(probe.firstVideo)
          let audio = try #require(probe.firstAudio)
          let signal = try #require(probe.firstSignal)
          try #require(abs(audio - video - 0.65) < 0.03, "PCM offset \(audio - video)s")
          try #require(abs(signal - video - 0.65) < 0.03, "Signal offset \(signal - video)s")
          markers = [1, 4]
        case "audio-ends-first":
          // The last decoded AAC block may straddle the 1.5 s trim. Require
          // both an intact soundtrack and two distinct pictures after it ends.
          let video = try #require(probe.firstVideo)
          try #require(abs(probe.audioEnd - video - 1.5) < 0.04, "Audio end \(probe.audioEnd)s")
          try #require(abs(probe.pcmSeconds - 1.5) < 0.04, "PCM length \(probe.pcmSeconds)s")
          markers = [8, 9]
        case "one-fps": markers = [0, 4]
        default: return
        }
        let start = try #require(probe.firstVideo)
        for marker in markers {
          let time = try #require(
            probe.stampTimes[marker], "Missing stamp \(marker) for \(item.id)")
          try #require(
            abs(time - start - Double(marker) / 4) < 0.05,
            "Stamp \(marker) appeared at \(time - start)s for \(item.id)")
        }
      }

      private func checkSamples(
        _ player: XVPPlayer, _ item: Catalog.Item, _ probe: MatrixProbe, forced: Bool
      )
        async throws -> String
      {
        let start = player.currentTime
        let progress =
          switch item.id {
          case "one-fps": 1.05
          case "audio-delay": 1.3
          case "audio-ends-first": 2.3
          default: 0.45
          }
        try await wait(player) {
          guard player.state == .playing, player.currentTime - start >= progress else {
            return false
          }
          return probe.unreadable
            || ((!item.hasVideo || probe.videoSpan >= 0.5)
              && (!item.hasAudio || (probe.audioSpan >= 0.2 && probe.pcmSeconds >= 0.25)))
        }
        try #require(!probe.unreadable, "Unreadable renderer sample for \(item.id)")
        try #require(!forced || !probe.usedVideoToolbox, "Unexpected hardware video for \(item.id)")
        if item.hasVideo {
          if item.expect == "freeze" {
            try #require(
              probe.firstStamp == 0 && probe.maxStamp == 0,
              "Expected frozen timecode for \(item.id)")
          } else if item.stamped {
            let first = try #require(probe.firstStamp)
            try #require(
              probe.orderedStamps && probe.maxStamp > first,
              "Invalid timecode for \(item.id): \(probe.summary)")
          } else {
            try #require(probe.changed, "Unchanged pixels for \(item.id)")
          }
        }
        if item.hasAudio {
          try #require(
            item.expect == "mute" ? probe.peak <= 32 : probe.signalSeconds >= 0.02,
            "Unexpected PCM for \(item.id): \(probe.summary)")
        }
        try checkTiming(item, probe)
        if item.id == "audio-flac" || item.id == "mkv-mpeg4-truehd" {
          // A moving clock alone misses repeated underruns between tiny packets.
          let buffers = try #require(player.software?.audioBuffers)
          try #require(
            buffers > 0 && probe.pcmSeconds >= Double(buffers) * 0.005,
            "\(item.id) submitted \(buffers) buffers for \(probe.pcmSeconds)s of PCM")
        }
        guard (item.duration ?? 0) >= 4, item.stamped || (!item.hasVideo && item.hasAudio)
        else { return probe.summary }
        return try await probe.summary + checkSeek(player, item, forced: forced)
      }

      private func checkSeek(_ player: XVPPlayer, _ item: Catalog.Item, forced: Bool) async throws
        -> String
      {
        player.pause()
        let after = MatrixProbe()
        after.observe(player)
        let target = 3.25
        try await player.seek(to: target)
        var seek = ""
        if item.stamped {
          try await wait(player) { after.firstStamp != nil || after.unreadable }
          let stamp = try #require(after.firstStamp)
          let start = try #require(after.firstVideo)
          let end = try #require(after.firstVideoEnd)
          let expected = item.expect == "freeze" ? 0...0 : 12...14
          try #require(
            expected.contains(stamp) && start <= target + 0.1 && end >= target - 0.01,
            "Seek for \(item.id) landed at stamp \(stamp) covering \(start)...\(end)")
          if item.id == "one-fps" {
            // The frame at 3.0 s covers the target until 4.0 s.
            let time = try #require(after.firstVideo)
            try #require(stamp == 12 && abs(time - 3) < 0.001, "Wrong covering frame at \(time)s")
            try #require(abs(player.currentTime - 3.25) < 0.001, "Seek lost its subframe position")
          } else if item.id == "audio-ends-first" {
            try #require(after.pcmSeconds == 0, "Stale PCM after seeking beyond audio EOF")
          }
          seek = ", seek stamp \(stamp)"
        }
        try #require(
          player.state == .paused && abs(player.currentTime - target) < 0.1,
          "Paused clock for \(item.id) landed at \(player.currentTime)")
        let audio = item.hasAudio && item.id != "audio-ends-first"
        let videoSpan = item.id == "one-fps" ? 0.9 : 0.15
        player.play()
        try await wait(player) {
          after.unreadable
            || (player.state == .playing && player.currentTime >= target + 0.2
              && (!item.hasVideo || after.videoSpan >= videoSpan)
              && (!audio || after.audioSpan >= 0.1))
        }
        try #require(!after.unreadable && (!forced || !after.usedVideoToolbox))
        if audio {
          let start = try #require(after.firstAudio)
          let end = try #require(after.firstAudioEnd)
          try #require(
            start <= target + 0.15 && end >= target - 0.01,
            "Post-seek audio for \(item.id) started at \(start)...\(end)")
          try #require(
            item.expect == "mute" ? after.peak <= 32 : after.signalSeconds >= 0.01,
            "Unexpected post-seek PCM for \(item.id): \(after.summary)")
        } else {
          try #require(after.pcmSeconds == 0)
        }
        if !item.hasVideo { return ", audio seek \(after.audioSpan)" }
        if item.expect == "freeze" {
          try #require(after.maxStamp == 0)
        } else {
          try #require(after.orderedStamps, "Invalid post-seek timecode for \(item.id)")
        }
        return seek + ", resumed video \(after.videoSpan) audio \(after.audioSpan)"
      }
    #endif
  }
#endif
