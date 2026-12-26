#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  private let fixture = ProcessInfo.processInfo.environment["XVP_ANGLES"]

  extension CodecTests {
    @Test(.enabled(if: fixture != nil))
    func cameraAngles() async throws {
      let url = URL(fileURLWithPath: try #require(fixture))
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      var options = XVPOptions()
      options.hardware = false
      options.videoTrack = 0
      try await player.open(url, options: options)
      let videos = try #require(player.media).tracks.filter { $0.kind == .video }
      #expect(videos.map(\.id) == [0, 2])
      #expect(videos.map(\.title) == ["Front", "Side"])
      try await player.select(.audio, id: 3)
      try await player.seek(to: 1.38)
      let reader = player.software?.worker
      for bad: Int32? in [nil, -1, 1, 99] {
        await #expect(throws: XVPError.invalidSource) { try await player.select(.video, id: bad) }
        #expect(player.software?.worker == reader)
      }
      for id: Int32 in [2, 0, 2, 0] {
        let moving = player.wantsPlayback
        let now = player.currentTime
        let probe = MatrixProbe(captureReference: true)
        probe.observe(player)
        try await player.select(.video, id: id)
        #expect(player.wantsPlayback == moving)
        if !moving { #expect(player.state == .paused) }
        let selected = try #require(player.media).tracks.filter(\.selected)
        #expect(selected.contains { $0.kind == .video && $0.id == id })
        #expect(selected.contains { $0.kind == .audio && $0.id == 3 })
        let first = try #require(probe.firstVideo)
        let stamp = try #require(probe.firstStamp)
        #expect(abs(first - now) < 0.1)
        #expect(abs(Double(stamp) / 4 - now) < 0.35)
        let preview = try #require(try await player.scrubPreview(at: 1.38))
        let crop = try #require(
          preview.cropping(
            to: CGRect(x: preview.width / 2, y: preview.height / 2, width: 1, height: 1)))
        let context = try #require(
          CGContext(
            data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(crop, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        let rgb = try #require(context.data).assumingMemoryBound(to: UInt8.self)
        let blue = rgb[0] < 30 && rgb[1] < 30 && rgb[2] > 220
        #expect(blue == (id == 2))
        if !moving { player.play() }
        try await wait(player) {
          probe.pcmSeconds >= 0.45 && player.state == .playing && player.currentTime > now + 0.2
        }
        let data = try #require(probe.capture)
        #expect(data.width == (id == 2 ? 320 : 480))
        #expect(data.height == (id == 2 ? 180 : 270))
        let image = try #require(data.pictures.first)
        let center = image[6 * 16 + 8]
        // The blue overlay on the side camera is constant across the central quarter.
        let middle = (4...7).flatMap { row in (5...10).map { image[row * 16 + $0] } }
        let flat = try Int(#require(middle.max())) - Int(#require(middle.min())) <= 8
        #expect(flat == (id == 2))
        if id == 2 { #expect((30...55).contains(center)) }
        try #require(data.rate > 0 && data.left.count >= data.rate / 3)
        let window = data.left.dropFirst(data.rate / 12).prefix(data.rate / 4)
        let hz = zip(window, window.dropFirst()).filter { $0 <= 0 && $1 > 0 }.count * 4
        #expect(abs(hz - 750) <= 8)
        print(
          "XVP ANGLE id=\(id) moving=\(moving) time=\(now) first=\(first) stamp=\(stamp) "
            + "center=\(center) width=\(data.width) hz=\(hz)")
      }
      try await player.shutdown(timeout: .seconds(2))
      try await player.open(url, decoding: .native)
      await #expect(throws: XVPError.invalidSource) { try await player.select(.video, id: 0) }
      try await player.shutdown(timeout: .seconds(2))
      options.videoTrack = 1
      await #expect(throws: (any Error).self) { try await player.open(url, options: options) }
      #expect(player.progress.videoFrames == 0)
    }
  }
#endif
