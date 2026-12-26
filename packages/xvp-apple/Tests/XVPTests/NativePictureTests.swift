import AVFoundation
import Testing

@testable import XVP

#if os(macOS)
  import AppKit
#endif

#if DEBUG && (os(macOS) || os(tvOS) || (os(iOS) && targetEnvironment(simulator)))
  extension CodecTests {
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"))
    func nativePicturesAcrossSeek() async throws {
      try await checkNativePictures("mp4-h264-aac", transfer: nil)
    }

    #if os(iOS) || os(macOS)
      @Test(
        .enabled(if: ProcessInfo.processInfo.environment["XVP_HARNESS"] == "1"),
        arguments: ["smpte2084", "arib-std-b67"])
      func nativeHDRPictures(_ id: String) async throws {
        let transfer =
          id == "smpte2084"
          ? kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ
          : kCVImageBufferTransferFunction_ITU_R_2100_HLG
        try await checkNativePictures(id, transfer: transfer)
      }
    #endif

    private func checkNativePictures(_ id: String, transfer: CFString?) async throws {
      let url = try labURL("/media/\(id).mp4")
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(url, decoding: .native)
      let item = try #require(player.output.currentItem)
      #if os(macOS)
        var window: NSPanel?
        var destination: NSScreen?
        let layer = AVPlayerLayer()
        defer {
          layer.player = nil
          window?.close()
        }
        if transfer != nil && ProcessInfo.processInfo.environment["XVP_MOVE_HDR"] == "1" {
          _ = NSApplication.shared
          let screens = NSScreen.screens
          try #require(screens.count >= 2)
          layer.player = player.output
          window = try panel(layer, on: screens[0])
          destination = screens[1]
          for screen in screens.prefix(2) {
            let current = screen.maximumExtendedDynamicRangeColorComponentValue
            let potential = screen.maximumPotentialExtendedDynamicRangeColorComponentValue
            print(
              "XVP HDR screenHz=\(screen.maximumFramesPerSecond) current=\(current) potential=\(potential)"
            )
          }
          try await wait(player) { window?.screen === screens[0] && layer.isReadyForDisplay }
        }
      #endif
      let output = AVPlayerItemVideoOutput(outputSettings: [
        kCVPixelBufferPixelFormatTypeKey as String: transfer == nil
          ? kCVPixelFormatType_32BGRA
          : kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange
      ])
      item.add(output)
      defer { item.remove(output) }
      let probe = MatrixProbe()

      func inspect(_ image: CVPixelBuffer) -> Int? {
        if let transfer {
          #expect(
            CVPixelBufferGetPixelFormatType(image)
              == kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange)
          for (key, expected) in [
            (kCVImageBufferColorPrimariesKey, kCVImageBufferColorPrimaries_ITU_R_2020),
            (kCVImageBufferYCbCrMatrixKey, kCVImageBufferYCbCrMatrix_ITU_R_2020),
            (kCVImageBufferTransferFunctionKey, transfer),
          ] {
            let tag = CVBufferCopyAttachment(image, key, nil)
            if let tag {
              #expect(CFEqual(tag, expected))
            } else {
              Issue.record("Missing native HDR tag \(key)")
            }
          }
        }
        return probe.picture(image)
      }

      // Only pull at the actual item clock. A request at a future time would
      // not prove that AVPlayer advanced or that its paused seek took effect.
      func picture(after previous: Int? = nil) async throws -> Int {
        var stamp: Int?
        var display = CMTime.invalid
        var time = CMTime.invalid
        try await wait(player) {
          time = item.currentTime()
          guard time.isNumeric, output.hasNewPixelBuffer(forItemTime: time) else { return false }
          if #available(iOS 26, macOS 26, tvOS 26, *) {
            let frame = output.pixelBufferAndDisplayTime(forItemTime: time)
            guard let image = frame.pixelBuffer else { return false }
            display = frame.itemTimeForDisplay
            stamp = image.withUnsafeBuffer { inspect($0) }
          } else {
            guard
              let image = output.copyPixelBuffer(forItemTime: time, itemTimeForDisplay: &display)
            else { return false }
            stamp = inspect(image)
          }
          guard let previous, let stamp else { return true }
          return stamp < previous || stamp >= previous + 2
        }
        let value = try #require(stamp)
        print(
          "XVP AVPLAYER stamp=\(value) pts=\(display.seconds) item=\(time.seconds) host=\(PlaybackProbe.host) media=\(id)"
        )
        try #require(abs(display.seconds - time.seconds) < 0.1)
        // The fixture encodes floor(PTS * 4). Allow one frame of rounding.
        try #require((-0.05...0.30).contains(display.seconds - Double(value) / 4))
        return value
      }

      player.play()
      let first = try await picture()
      let advanced = try await picture(after: first)
      try #require(player.state == .playing && advanced >= first + 2 && advanced < 13)
      player.pause()
      #if os(macOS)
        if let window, let destination {
          let frame = destination.visibleFrame
          window.setFrameTopLeftPoint(NSPoint(x: frame.maxX - 340, y: frame.minY + 200))
          try await wait(player) { window.screen === destination && layer.isReadyForDisplay }
        }
      #endif
      // Center the seek inside stamp 13, away from either bit transition.
      let target = 3.375
      try await player.seek(to: target)
      let paused = try await picture()
      try #require(paused == 13 && player.state == .paused && player.output.rate == 0)
      try #require(abs(player.currentTime - target) < 0.05)
      player.play()
      let resumed = try await picture(after: paused)
      try #require(player.state == .playing && resumed >= paused + 2)
      #if os(macOS)
        if let window, let destination {
          #expect(window.screen === destination && layer.isReadyForDisplay)
        }
      #endif
      try #require(player.output.currentItem === item && !player.usesSoftwareDecoding)
      try #require(player.reconnectAttempts == 0)
    }
  }
#endif
