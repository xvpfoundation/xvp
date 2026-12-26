#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  private let soundtrack = ProcessInfo.processInfo.environment["XVP_SOUNDTRACK"]

  @MainActor private final class SoundtrackProbe {
    var pictures: [Int] = []
    var first: Int?
    var end: Int?
    var samples = 0
    var failures = 0

    init(_ player: XVPPlayer, channel: Int, delay: Int = 0) {
      SoftwareOutput.observeSubmission = { [weak player, weak self] output, sample in
        guard let self, player?.software === output else { return }
        let time = sample.presentationTimeStamp
        if let pixels = sample.imageBuffer {
          let n = Int((time.seconds * 24).rounded())
          guard CVPixelBufferGetPlaneCount(pixels) == 2,
            CVPixelBufferGetWidth(pixels) == 128, CVPixelBufferGetHeight(pixels) == 64,
            CVPixelBufferLockBaseAddress(pixels, .readOnly) == kCVReturnSuccess
          else {
            Issue.record("Missing picture")
            return
          }
          defer { CVPixelBufferUnlockBaseAddress(pixels, .readOnly) }
          let row = CVPixelBufferGetBaseAddressOfPlane(pixels, 0)?.assumingMemoryBound(
            to: UInt8.self)
          if row.map({ Int($0[32]) }) != 32 + n * 2 || abs(time.seconds - Double(n) / 24) > 0.000002
          {
            self.failures += 1
          }
          self.pictures.append(n)
        } else {
          let start = Int(time.value) - delay
          if time.timescale != 48000 || (self.end ?? start) != start { self.failures += 1 }
          if self.first == nil { self.first = start }
          self.end = start + sample.numSamples
          do {
            try sample.withAudioBufferList { list, _ in
              guard list.count == 1, let bytes = list[0].mData,
                Int(list[0].mDataByteSize) == sample.numSamples * 4
              else {
                Issue.record("Missing stereo samples")
                return
              }
              let pcm = bytes.assumingMemoryBound(to: Int16.self)
              for i in 0..<sample.numSamples {
                let t = start + i
                if Int(pcm[2 * i + channel]) != 1000 + t / 2000
                  || Int(pcm[2 * i + 1 - channel]) != -100 - t % 2000
                {
                  self.failures += 1
                }
              }
              self.samples += sample.numSamples
            }
          } catch { Issue.record(error) }
        }
      }
    }
  }

  extension CodecTests {
    @Test(.enabled(if: soundtrack != nil))
    func externalSoundtrack() async throws {
      let dir = URL(filePath: try #require(soundtrack))
      let picture = dir.appending(path: "picture.mov")
      var options = XVPOptions()
      options.hardware = false
      options.externalAudio = dir.appending(path: "soundtrack.mov")
      let inventory = try await XVPMedia.inspect(picture, options: options)
      let audio = inventory.tracks.filter { $0.kind == .audio }
      try #require(audio.count == 2)
      #expect(audio.allSatisfy { $0.sampleRate == 48000 && $0.channels == 2 })
      #expect(Set(inventory.tracks.map(\.id)).count == 3)
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      let initial = SoundtrackProbe(player, channel: 0)
      try await player.open(picture, options: options)
      try await wait(player) { !initial.pictures.isEmpty && initial.samples > 0 }
      #expect(initial.failures == 0 && initial.first == 0 && initial.pictures.first == 0)
      #expect(player.usesSoftwareDecoding && player.state == .paused)
      for channel in [0, 1] {
        let probe = SoundtrackProbe(player, channel: channel)
        if channel == 0 {
          try await player.seek(to: 1.375)
        } else {
          try await player.select(.audio, id: audio[channel].id)
        }
        try await wait(player) { !probe.pictures.isEmpty && probe.samples > 0 }
        let first = try #require(probe.first)
        print(
          "XVP SOUNDTRACK switched=\(channel) first=\(first) picture=\(probe.pictures[0]) errors=\(probe.failures)"
        )
        #expect(probe.pictures.first == 33 && first <= 66000 && first + 1024 > 66000)
        #expect(probe.failures == 0 && player.state == .paused)
        #expect(
          player.media?.tracks.contains {
            $0.kind == .audio && $0.id == audio[channel].id && $0.selected
          } == true)
      }
      player.play()
      try await wait(player) { player.currentTime > 1.6 }
      for channel in [0, 1] {
        let moving = SoundtrackProbe(player, channel: channel)
        let before = player.currentTime
        try await player.select(.audio, id: audio[channel].id)
        try await wait(player) {
          player.state == .playing && moving.samples >= 4800 && moving.pictures.count >= 3
        }
        let pictureTime = Double(try #require(moving.pictures.first)) / 24
        let soundTime = Double(try #require(moving.first)) / 48000
        #expect(abs(pictureTime - before) <= 1.0 / 24 + 0.000002)
        #expect(abs(pictureTime - soundTime) <= 1.0 / 24 + 0.000002)
        #expect(moving.failures == 0)
      }
      player.pause()
      let replay = SoundtrackProbe(player, channel: 1)
      try await player.seek(to: 0)
      player.play()
      try await wait(player) { player.state == .ended }
      print(
        "XVP SOUNDTRACK frames=\(replay.pictures.count) samples=\(replay.samples) errors=\(replay.failures)"
      )
      #expect(replay.pictures == Array(0..<72))
      #expect(replay.first == 0 && replay.samples == 144000 && replay.failures == 0)
      player.close()
      options.audioDelay = 0.125
      let delayed = SoundtrackProbe(player, channel: 0, delay: 6000)
      try await player.open(picture, autoplay: true, options: options)
      try await wait(player) { player.state == .ended }
      #expect(
        delayed.samples == 144000 && delayed.failures == 0 && delayed.pictures == Array(0..<72))
    }

    @Test(.enabled(if: soundtrack != nil))
    func externalSoundtrackRejections() async throws {
      let dir = URL(filePath: try #require(soundtrack))
      let video = dir.appending(path: "picture.mov")
      let sound = dir.appending(path: "soundtrack.mov")
      let remote = try #require(URL(string: "https://example.invalid/sound.mov"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      for (main, other) in [
        (video, remote), (remote, sound), (video, dir.appending(path: "short.wav")), (sound, video),
        (video, dir),
      ] {
        var options = XVPOptions()
        options.externalAudio = other
        await #expect(throws: XVPError.self) { try await player.open(main, options: options) }
        #expect(player.progress.videoFrames == 0 && player.progress.audioBuffers == 0)
      }
      try await player.open(video, decoding: .software)
      try await wait(player) { player.progress.videoFrames > 0 && player.progress.audioBuffers > 0 }
    }
  }
#endif
