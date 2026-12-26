#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import AVFoundation
  import Testing

  @testable import XVP

  private let projectionDir = ProcessInfo.processInfo.environment["XVP_PROJECTION"]

  @MainActor private final class Camera {
    var view = XVPProjection()
  }

  private func sample(_ image: CGImage, _ x: Int, _ y: Int, _ target: [Int]) throws {
    let patch = try #require(image.cropping(to: CGRect(x: x, y: y, width: 1, height: 1)))
    let space = try #require(CGColorSpace(name: CGColorSpace.sRGB))
    let context = try #require(
      CGContext(
        data: nil, width: 1, height: 1, bitsPerComponent: 8,
        bytesPerRow: 4, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.draw(patch, in: CGRect(x: 0, y: 0, width: 1, height: 1))
    let data = try #require(context.data).assumingMemoryBound(to: UInt8.self)
    let rgb = (0..<3).map { Int(data[$0]) }
    print("XVP METAL x=\(x) y=\(y) rgb=\(rgb) expected=\(target)")
    #expect(zip(rgb, target).allSatisfy { abs($0 - $1) <= 12 })
  }

  extension CodecTests {
    #if os(macOS)
      @Test(.enabled(if: projectionDir != nil), arguments: [false, true])
      func movingMetalPictures(_ hardware: Bool) async throws {
        let url = URL(filePath: try #require(projectionDir)).appending(path: "quadrants.mp4")
        let player = XVPPlayer()
        player.isMuted = true
        defer { player.close() }
        var options = XVPOptions()
        options.hardware = hardware
        let renderer = try await XVPMetalRenderer.prepare(
          width: 320, height: 160,
          shader: """
            float3 shade(float3 rgb, float2 uv, float seconds) {
              return fmod(floor(seconds), 2.0) < 1.0 ? rgb.bgr : 1.0 - rgb;
            }
            """)
        let sink = player.makeMetalPictureOutput(renderer)
        try await player.open(url, decoding: .software, options: options)
        for t in [0.0, 3.0, 2.0, 1.0] {
          if t > 0 { try await player.seek(to: t) }
          player.play()
          try await wait(player) {
            player.currentTime >= t + 0.4 && (sink.latest?.time ?? -1) >= t + 0.4
          }
          player.pause()
          let frame = try #require(sink.latest)
          #expect(player.progress.usesVideoToolbox == hardware)
          #expect(frame.time < t + 1 && sink.failures == 0 && sink.rendered > 1)
          try sample(frame.image, 80, 40, Int(t).isMultiple(of: 2) ? [0, 0, 255] : [0, 255, 255])
          print(
            "XVP CUSTOM vt=\(hardware) t=\(frame.time) rendered=\(sink.rendered) superseded=\(sink.superseded)"
          )
        }
        try await player.shutdown(timeout: .seconds(2))
        #expect(sink.latest == nil && sink.rendered == 0)
      }
    #endif

    @Test(.enabled(if: projectionDir != nil), arguments: ["mov", "mp4"])
    func projection(_ ext: String) async throws {
      let url = URL(filePath: try #require(projectionDir)).appending(path: "quadrants." + ext)
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let renderer = try await XVPMetalRenderer.prepare(width: 160, height: 80)
      let camera = Camera()
      let sink = player.makeMetalPictureOutput(renderer) { camera.view }
      var options = XVPOptions()
      options.hardware = false
      try await player.open(url, decoding: .software, options: options)
      func picture() async throws -> CGImage {
        try await wait(player) { sink.latest != nil || sink.failures > 0 }
        #expect(sink.failures == 0)
        let image = try #require(sink.latest).image
        #expect(image.width == 160 && image.height == 80)
        return image
      }
      var t = 0.0
      func pan(_ view: XVPProjection) async throws -> CGImage {
        t += 0.25
        camera.view = view
        try await player.seek(to: t)
        let image = try await picture()
        #expect(try #require(sink.latest).time >= t - 0.001)
        return image
      }
      let red = [255, 0, 0]
      let green = [0, 255, 0]
      let blue = [0, 0, 255]
      let white = [255, 255, 255]
      let frame = try await picture()
      try sample(frame, 40, 20, red)
      try sample(frame, 120, 20, blue)
      try sample(frame, 40, 60, green)
      try sample(frame, 120, 60, white)
      for (eye, a, b) in [
        (XVPProjection.Region.left, red, green), (.right, blue, white),
        (.top, red, blue), (.bottom, green, white),
      ] {
        let half = try await pan(XVPProjection(region: eye))
        try sample(half, 20, 20, a)
        try sample(half, 140, 60, b)
      }
      for (yaw, pitch, expected) in [
        (Float(-90), Float(45), red), (90, 45, blue),
        (-90, -45, green), (90, -45, white),
      ] {
        let view = try #require(XVPProjection(yaw: yaw, pitch: pitch, fieldOfView: 80))
        let center = try await pan(view)
        try sample(center, 80, 40, expected)
      }
      let seam = try await pan(try #require(XVPProjection(yaw: 180, pitch: 40, fieldOfView: 80)))
      try sample(seam, 60, 40, blue)
      try sample(seam, 100, 40, red)
      let right = try await pan(
        try #require(XVPProjection(region: .right, yaw: -90, pitch: 45, fieldOfView: 80)))
      try sample(right, 80, 40, blue)
    }

    @Test(.enabled(if: projectionDir != nil))
    func metalShader() async throws {
      for (w, h) in [(0, 64), (4097, 1), (4096, 2305), (1, Int.max)] {
        await #expect(throws: XVPMetalRenderer.Failure.invalidSettings) {
          try await XVPMetalRenderer.prepare(width: w, height: h)
        }
      }
      await #expect(throws: XVPMetalRenderer.Failure.invalidSettings) {
        try await XVPMetalRenderer.prepare(
          width: 4, height: 4,
          shader: String(repeating: " ", count: 16385))
      }
      for (yaw, pitch, fov) in [
        (Float.nan, Float(0), Float(90)), (181, 0, 60), (0, 91, 60),
        (0, .infinity, 60), (0, 0, .nan), (0, 0, 9), (0, 0, 151),
      ] {
        #expect(XVPProjection(yaw: yaw, pitch: pitch, fieldOfView: fov) == nil)
      }
      let url = URL(filePath: try #require(projectionDir)).appending(path: "quadrants.mp4")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let shader = """
        float3 shade(float3 rgb, float2 uv, float seconds) {
          return seconds < 1.0 ? rgb.bgr : (uv.y < 0.5 ? 1.0 - rgb : rgb);
        }
        """
      let renderer = try await XVPMetalRenderer.prepare(width: 319, height: 159, shader: shader)
      let sink = player.makeMetalPictureOutput(renderer)
      try await player.open(url, decoding: .software)
      try await wait(player) { sink.latest != nil }
      let initial = try #require(sink.latest).image
      #expect(initial.width == 319 && initial.height == 159)
      try sample(initial, 80, 40, [0, 0, 255])
      await #expect(throws: (any Error).self) {
        try await XVPMetalRenderer.prepare(width: 8, height: 8, shader: "bad function")
      }
      let task = Task { try await XVPMetalRenderer.prepare(width: 8, height: 8) }
      task.cancel()
      await #expect(throws: CancellationError.self) { try await task.value }
      try await player.seek(to: 2)
      try await wait(player) { sink.latest != nil }
      let selected = try #require(sink.latest)
      #expect(selected.time >= 2 && sink.failures == 0)
      try sample(selected.image, 80, 40, [0, 255, 255])
      try sample(selected.image, 80, 120, [0, 255, 0])
      try sample(selected.image, 5, 5, [255, 255, 255])
      let fallback = try #require(player.makePictureOutput())
      #expect(sink.latest == nil)
      try await player.seek(to: 0)
      try await wait(player) { fallback.latest != nil }
      try sample(try #require(fallback.latest).image, 120, 60, [255, 0, 0])
    }

    @Test(.enabled(if: projectionDir != nil))
    func metalLimits() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      let renderer = try await XVPMetalRenderer.prepare(width: 961, height: 481)
      let sink = player.makeMetalPictureOutput(renderer) { XVPProjection(region: .left) }
      for width in [481, 4098] {
        var pixels: CVPixelBuffer?
        try #require(
          CVPixelBufferCreate(
            nil, width, 240, kCVPixelFormatType_32BGRA, nil,
            &pixels) == kCVReturnSuccess)
        sink.submit(try #require(pixels), time: 0)
        try await wait(player) { sink.failures == 1 || sink.latest != nil }
        #expect(sink.latest == nil && sink.failures == 1)
        sink.reset()
      }
      let url = URL(filePath: try #require(projectionDir)).appending(path: "quadrants.mov")
      try await player.open(url, decoding: .software)
      try await wait(player) { sink.latest != nil || sink.failures > 0 }
      let image = try #require(sink.latest).image
      #expect(image.width == 961 && image.height == 481)
      // No blue or white from the adjacent eye at the last output pixel.
      try sample(image, 960, 120, [255, 0, 0])
      try sample(image, 960, 360, [0, 255, 0])
    }

    @Test(.enabled(if: projectionDir != nil))
    func metalColors() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      var options = XVPOptions()
      options.hardware = false
      let renderer = try await XVPMetalRenderer.prepare(width: 160, height: 80)
      let sink = player.makeMetalPictureOutput(renderer)
      for name in ["quadrants.mp4", "quadrants.mov", "large.mov"] {
        let url = URL(filePath: try #require(projectionDir)).appending(path: name)
        var size = 0
        SoftwareOutput.observeSubmission = { [weak player] output, sample in
          guard player?.software === output, let pixels = sample.imageBuffer, size == 0 else {
            return
          }
          size = CVPixelBufferGetDataSize(pixels)
          let format = CVPixelBufferGetPixelFormatType(pixels)
          let matrix = CVBufferCopyAttachment(pixels, kCVImageBufferYCbCrMatrixKey, nil)
          print("XVP SURFACE file=\(name) format=\(format) bytes=\(size)")
          if name == "quadrants.mov" {
            #expect(format == kCVPixelFormatType_32BGRA && matrix == nil)
          } else {
            #expect(format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)
            let expected =
              name == "large.mov"
              ? kCVImageBufferYCbCrMatrix_ITU_R_601_4 : kCVImageBufferYCbCrMatrix_ITU_R_709_2
            #expect(matrix.map { CFEqual($0, expected) } == true)
          }
        }
        try await player.open(url, decoding: .software, options: options)
        try await wait(player) { sink.latest != nil || sink.failures > 0 }
        let frame = try #require(sink.latest).image
        #expect(size > 0 && size <= 4096 * 2304 * 3 / 2)
        try sample(frame, 40, 20, [255, 0, 0])
        try sample(frame, 40, 60, [0, 255, 0])
        player.close()
      }
    }
  }
#endif
