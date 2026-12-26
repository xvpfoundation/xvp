import Foundation
import Testing

@testable import XVP

#if DEBUG && (targetEnvironment(simulator) || os(macOS))
  // The downloaded samples stay outside the package. Only read the manifest
  // when the runner explicitly requests its group of local files.
  private struct ConformanceClip: Sendable, CustomTestStringConvertible {
    let group, file: String
    var video = "none"
    var audio = "none"
    var testDescription: String { "\(group)/\(file)" }
    var key: String { "XVP_TEST_" + group.uppercased() }

    static var enabled: Bool {
      ["XVP_TEST_CONFORMANCE", "XVP_TEST_EXTRA", "XVP_TEST_ELEMENTARY"].contains {
        ProcessInfo.processInfo.environment[$0] != nil
      }
    }

    static func requested() throws -> [Self] {
      let env = ProcessInfo.processInfo.environment
      var clips: [Self] = []
      if let directory = env["XVP_TEST_CONFORMANCE"] {
        struct Entry: Decodable {
          let codec, container: String
          let kind: XVPTrack.Kind
          let variant: String?
        }
        // The isolated and sanitized packages have different source roots.
        // Resolve from the lab's clips directory, independent of the build.
        let manifest = URL(fileURLWithPath: directory, isDirectory: true)
          .appending(path: "../../../lab/shared/conformance.json").standardizedFileURL
        let rows = try JSONDecoder().decode([Entry].self, from: Data(contentsOf: manifest))
        var files: Set<String> = []
        for row in rows {
          let file = row.codec + (row.variant.map { "-" + $0 } ?? "") + "." + row.container
          guard file.wholeMatch(of: /[a-z0-9_]+(-[a-z0-9]+)?\.[a-z0-9]+/) != nil,
            files.insert(file).inserted, row.kind != .subtitle
          else { throw CocoaError(.fileReadCorruptFile) }
          // Two unremuxed video originals retain a second, audible track.
          let companion = ["h263i.avi": "mp3", "rv30.rm": "cook"][file]
          clips.append(
            Self(
              group: "conformance", file: file,
              video: row.kind == .video ? row.codec : "none",
              audio: row.kind == .audio ? row.codec : companion ?? "none"))
        }
        guard !files.isEmpty else { throw CocoaError(.fileReadCorruptFile) }
      }
      if env["XVP_TEST_EXTRA"] != nil {
        for name in [
          "aac_latm.ts", "ac3.ac3", "dts.dts", "eac3.eac3", "mlp.mkv",
          "pcm_s32be.aiff", "ra_144.mkv",
        ] {
          clips.append(Self(group: "extra", file: name, audio: String(name.prefix { $0 != "." })))
        }
        clips.append(Self(group: "extra", file: "msrle.avi", video: "msrle"))
      }
      if env["XVP_TEST_ELEMENTARY"] != nil {
        clips += [
          Self(group: "elementary", file: "clip.h264", video: "h264"),
          Self(group: "elementary", file: "clip.hevc", video: "hevc"),
          Self(group: "elementary", file: "clip.m4v", video: "mpeg4"),
          Self(group: "elementary", file: "clip.mpeg2video", video: "mpeg2video"),
          Self(group: "elementary", file: "nb.amr", audio: "amr_nb"),
          Self(group: "elementary", file: "wb.amr", audio: "amr_wb"),
        ]
      }
      return clips
    }
  }

  extension CodecTests {
    @Test(
      .enabled(if: ConformanceClip.enabled), .serialized,
      arguments: try ConformanceClip.requested())
    private func localConformance(_ clip: ConformanceClip) async throws {
      let id = "host=\(PlaybackProbe.host) group=\(clip.group) file=\(clip.file)"
      let player = XVPPlayer()
      player.isMuted = true
      var options = XVPOptions()
      options.hardware = false
      let probe = MatrixProbe()
      probe.observe(player)
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }

      do {
        let path = try #require(ProcessInfo.processInfo.environment[clip.key])
        try #require(path.hasPrefix("/"), "\(clip.key) requires an absolute directory")
        let url = URL(fileURLWithPath: path, isDirectory: true).appending(path: clip.file)
        try #require(FileManager.default.isReadableFile(atPath: url.path), "Missing \(clip.file)")
        try await player.open(url, autoplay: true, decoding: .software, options: options)
        let output = try #require(player.software)
        let tracks = try #require(player.media?.tracks.filter(\.selected))
        let video = tracks.filter { $0.kind == .video }
        let audio = tracks.filter { $0.kind == .audio }
        try #require(video.map(\.codec) == (clip.video == "none" ? [] : [clip.video]))
        try #require(audio.map(\.codec) == (clip.audio == "none" ? [] : [clip.audio]))

        // The shortest sample is one second. Raw streams can lack duration
        // metadata, so test the playback clock and submitted content directly.
        func measured() -> Bool {
          let image =
            video.isEmpty
            ? output.videoFrames == 0
            : output.videoFrames >= 2 && probe.videoSpan >= 0.4 && probe.changed
          let sound =
            audio.isEmpty
            ? output.audioBuffers == 0
            : output.audioBuffers >= 2 && probe.audioSpan >= 0.2 && probe.pcmSeconds >= 0.25
              && probe.signalSeconds >= 0.02 && probe.peak > 32
          return image && sound && player.currentTime.isFinite && player.currentTime >= 0.4
        }
        try await wait(player, timeout: .seconds(8)) {
          probe.unreadable || probe.usedVideoToolbox || player.software !== output
            || player.state == .ended || (player.state == .playing && measured())
        }
        try #require(player.software === output && !player.isLive && player.reconnectAttempts == 0)
        try #require(!probe.usedVideoToolbox && !probe.unreadable && measured())
        if clip.file == "atrac3p-wave.wav" {
          // A WAV packet can contain two ATRAC3+ blocks. If both get the
          // same timestamp, the first two clock checks still pass while
          // nearly half the decoded sound overlaps.
          let start = try #require(probe.firstAudio)
          let span = probe.audioEnd - start
          try #require(abs(span - probe.pcmSeconds) < 0.001)
        }
        print(
          "XVP CONFORMANCE PASS \(id) video=\(clip.video) audio=\(clip.audio) decoder=CPU"
            + " clock=\(player.currentTime) frames=\(output.videoFrames) videoSpan=\(probe.videoSpan)"
            + " changed=\(probe.changed) buffers=\(output.audioBuffers) audioSpan=\(probe.audioSpan)"
            + " pcm=\(probe.pcmSeconds) signal=\(probe.signalSeconds) peak=\(probe.peak)")
      } catch {
        print("XVP CONFORMANCE FAIL \(id) clock=\(player.currentTime) \(probe.summary) \(error)")
        throw error
      }
    }
  }
#endif
