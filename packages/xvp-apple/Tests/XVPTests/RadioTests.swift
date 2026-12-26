#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import Testing

  @testable import XVP

  private let radioPort = ProcessInfo.processInfo.environment["XVP_RADIO_PORT"]

  extension CodecTests {
    @Test(.enabled(if: radioPort != nil))
    func radioTitles() async throws {
      let port = try #require(radioPort.flatMap(UInt16.init))
      let base = try #require(URL(string: "http://127.0.0.1:\(port)"))
      let station = base.appending(path: "radio-mp3")
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      var options = XVPOptions()
      options.icyMetadata = true
      options.requestTimeoutMs = 1800
      await #expect(throws: XVPError.playbackFailed(code: -1)) {
        try await player.open(station, options: options)
      }
      options.mode = .live
      await #expect(throws: XVPError.playbackFailed(code: -1)) {
        try await player.open(base.appending(path: "radio-invalid"), options: options)
      }
      let probe = MatrixProbe(captureReference: true)
      probe.observe(player)
      try await player.open(station, options: options)
      #expect(player.isLive && player.seekableRange == nil && player.radioTitle == nil)
      player.play()
      let output = try #require(player.software)
      for (title, time) in [("صوت", 0.504), ("Signal <b>two</b>", 1.008), ("", 2.04)] {
        try await wait(player) { (player.radioTitle ?? "") == title }
        print("XVP RADIO expected=\(time) actual=\(output.position) title=\(title)")
        #expect(abs(output.position - time) < 0.1)
        if title == "صوت" {
          player.pause()
          try await Task.sleep(for: .milliseconds(650))
          #expect(player.radioTitle == title)
          #expect(abs(output.position - time) < 0.1)
          player.play()
        }
      }
      #expect(probe.signalSeconds >= 1.8 && probe.firstVideo == nil)
      let data = try #require(probe.capture)
      try #require(data.rate == 48_000 && data.left.count >= 24_000)
      // The reference decoder also sees 908 crossings/s during MP3
      // priming. Check energy at 750 Hz over the entire first window,
      // including that quiet prefix. Count crossings in the next window.
      var x = 0.0
      var y = 0.0
      var energy = 0.0
      for (i, sample) in data.left.prefix(12_000).enumerated() {
        let phase = Double(i) * 2 * .pi * 750 / Double(data.rate)
        let value = Double(sample)
        x += cos(phase) * value
        y += sin(phase) * value
        energy += value * value
      }
      let fraction = 2 * (x * x + y * y) / (12_000 * energy)
      #expect(fraction > 0.89)
      let window = data.left.dropFirst(12_000).prefix(12_000)
      let hz = zip(window, window.dropFirst()).filter { $0 <= 0 && $1 > 0 }.count * 4
      #expect(abs(hz - 750) <= 12)
      print(
        "XVP RADIO fraction=\(fraction) signal=\(probe.signalSeconds) hz=\(hz) gap=\(probe.maximumAudioGap)"
      )
      #expect(probe.maximumAudioGap < 0.001)
      #expect(player.reconnectAttempts == 0)
      try await player.open(station, autoplay: true, options: options)
      try await wait(player) { player.radioTitle == "صوت" }
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(clip, decoding: .software)
      #expect(player.radioTitle == nil && !player.isLive)
      try await player.shutdown(timeout: .seconds(4))
    }
  }
#endif
