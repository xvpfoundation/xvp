import Foundation
import Testing

@testable import XVP

#if DEBUG && (os(macOS) || os(tvOS) || (os(iOS) && targetEnvironment(simulator)))
  extension CodecTests {
    // xcodebuild forwards TEST_RUNNER_XVP_TEST_* without the TEST_RUNNER_ prefix.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_TEST_VVC"] != nil))
    func optionalVVC() async throws {
      try await checkDecoder(localInput("XVP_TEST_VVC"), codec: "vvc")
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_TEST_APE"] != nil))
    func optionalAPE() async throws {
      try await checkDecoder(localInput("XVP_TEST_APE"), codec: "ape")
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_TEST_AMR_NB"] != nil))
    func optionalAMRNB() async throws {
      try await checkDecoder(localInput("XVP_TEST_AMR_NB"), codec: "amr_nb")
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_TEST_AMR_WB"] != nil))
    func optionalAMRWB() async throws {
      try await checkDecoder(localInput("XVP_TEST_AMR_WB"), codec: "amr_wb")
    }

    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_TEST_SPEECH"] != nil))
    func optionalSpeech() async throws {
      let directory = try localInput("XVP_TEST_SPEECH")
      for (file, codec) in [
        ("amr-nb.3gp", "amr_nb"), ("amr-wb.3gp", "amr_wb"), ("gsm.mov", "gsm"),
        ("gsm-ms.wav", "gsm_ms"), ("speex.flv", "speex"),
      ] {
        try await checkDecoder(directory.appending(path: file), codec: codec)
      }
    }

    private func localInput(_ key: String) throws -> URL {
      let path = try #require(ProcessInfo.processInfo.environment[key])
      try #require(path.hasPrefix("/"), "\(key) requires an absolute path")
      return URL(fileURLWithPath: path)
    }

    private func checkDecoder(_ url: URL, codec: String) async throws {
      let name = url.lastPathComponent
      try #require(FileManager.default.isReadableFile(atPath: url.path), "Cannot read \(name)")
      let player = XVPPlayer()
      player.isMuted = true
      var options = XVPOptions()
      options.hardware = false
      let video = codec == "vvc"
      let initial = MatrixProbe()
      initial.observe(player)
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      try await player.open(url, autoplay: true, decoding: .software, options: options)
      try #require(player.usesSoftwareDecoding && !player.isLive)
      let track = try #require(
        player.media?.tracks.first { $0.selected && $0.kind == (video ? .video : .audio) })
      try #require(track.codec == codec, "Wrong codec for \(name)")
      let duration = try #require(player.duration)
      try #require(duration.isFinite && duration > 0)
      let format =
        video ? "\(track.width)x\(track.height)" : "\(track.channels)ch \(track.sampleRate)Hz"
      print(
        "XVP OPTIONAL \(name) codec=\(codec) \(format) duration=\(duration) CPU host=\(PlaybackProbe.host)"
      )

      func checkPlayback(_ probe: MatrixProbe, from start: Double) async throws {
        defer {
          let output =
            video
            ? "videoSpan=\(probe.videoSpan) changed=\(probe.changed)"
            : "audioSpan=\(probe.audioSpan) PCM=\(probe.pcmSeconds) signal=\(probe.signalSeconds) peak=\(probe.peak)"
          let span = probe.audioEnd - (probe.firstAudio ?? probe.audioEnd)
          let timing =
            video
            ? "" : " span=\(span) overlap=\(probe.maximumAudioOverlap) gap=\(probe.maximumAudioGap)"
          print("XVP OPTIONAL \(name) from=\(start) clock=\(player.currentTime) \(output)\(timing)")
        }
        try await wait(player) {
          let ready =
            video
            ? probe.videoSpan >= 0.2 && probe.changed
            : probe.audioSpan >= 0.2 && probe.pcmSeconds >= 0.25 && probe.signalSeconds >= 0.02
          return probe.unreadable
            || (ready && player.state == .playing && player.currentTime >= start + 0.2)
        }
        try #require(!probe.unreadable && !probe.usedVideoToolbox && player.reconnectAttempts == 0)
        if !video {
          // A moving playhead and a non-silent signal can both hide repeated
          // block timestamps. Check every boundary, including after a seek.
          let first = try #require(probe.firstAudio)
          let span = probe.audioEnd - first
          try #require(probe.maximumAudioOverlap < 0.001 && probe.maximumAudioGap < 0.001)
          try #require(abs(span - probe.pcmSeconds) < 0.001)
        }
      }

      try await checkPlayback(initial, from: player.currentTime)
      guard duration >= 1 else { return }
      // The short VVC sample has a random access point two thirds of the way through.
      let target = duration * (video ? 2.0 / 3.0 : 0.5)
      player.pause()
      let after = MatrixProbe()
      after.observe(player)
      try await player.seek(to: target)
      try #require(player.state == .paused && abs(player.currentTime - target) < 0.1)
      let landed = player.currentTime
      player.play()
      try await checkPlayback(after, from: landed)
      let first = try #require(video ? after.firstVideo : after.firstAudio)
      let end = try #require(video ? after.firstVideoEnd : after.firstAudioEnd)
      try #require(
        first <= target + 0.1 && end >= target - 0.01,
        "Seek to \(target) for \(name) landed at \(first)...\(end)")
    }
  }
#endif
