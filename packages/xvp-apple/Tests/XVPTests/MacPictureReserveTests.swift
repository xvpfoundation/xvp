#if os(macOS) || os(tvOS)
  import CoreVideo
  import Testing
  #if os(tvOS)
    import UIKit
  #endif

  @testable import XVP

  @MainActor
  struct MacPictureReserveTests {
    private func image(_ side: Int = 16) throws -> CVPixelBuffer {
      var buffer: CVPixelBuffer?
      let attributes = [kCVPixelBufferIOSurfacePropertiesKey: [:] as CFDictionary] as CFDictionary
      let status = CVPixelBufferCreate(
        nil, side, side, kCVPixelFormatType_32BGRA, attributes, &buffer)
      try #require(status == kCVReturnSuccess)
      return try #require(buffer)
    }

    @Test func heldPicturesRemainChargedAcrossFlushes() throws {
      var reserve = MacPictureReserve()
      var held: [CVPixelBuffer] = []
      for _ in 0..<12 {
        reserve.endBackpressure()
        let pixels = try image()
        held.append(pixels)
        #expect(reserve.admit(pixels, duration: 1 / 60, lead: 0.125) == true)
      }
      reserve.endBackpressure()
      let next = try image()
      #expect(reserve.outstanding == 12)
      #expect(reserve.admit(next, duration: 1 / 60, lead: 0.125) == false)
      held.removeAll()
      #expect(reserve.outstanding == 0)
      #expect(reserve.admit(next, duration: 1 / 60, lead: 0.125) == true)
    }

    @Test func releasingPixelsAloneCannotResetBackpressure() throws {
      var reserve = MacPictureReserve()
      for _ in 0..<8 {
        let pixels = try image()
        #expect(reserve.admit(pixels, duration: 1 / 60, lead: 0.125) == true)
      }
      let next = try image()
      #expect(reserve.outstanding == 0)
      #expect(reserve.admit(next, duration: 1 / 60, lead: 0.125) == false)
      reserve.endBackpressure()
      #expect(reserve.admit(next, duration: 1 / 60, lead: 0.125) == true)
    }

    @Test func bytesCanRunOutBeforeSlots() throws {
      var reserve = MacPictureReserve()
      let pixels = try image(2048)
      #expect(reserve.admit(pixels, duration: 0.04, lead: 0.125) == false)
      #expect(reserve.admit(pixels, duration: 0.02, lead: 0.25) == false)
      #expect(reserve.admit(pixels, duration: 0.02, lead: 0.125) == true)
      #expect(reserve.admit(pixels, duration: 0.02, lead: 0.125) == false)
      reserve.endBackpressure()
      #expect(reserve.admit(pixels, duration: 0.02, lead: 0.125) == true)
      reserve.endBackpressure()
      #expect(reserve.admit(pixels, duration: 0.02, lead: 0.125) == false)
    }

    @Test func pressureDisablesFutureAdmissions() {
      let player = XVPPlayer()
      #expect(!player.prefersPictureReserve)
      player.prefersPictureReserve = true
      #if os(tvOS)
        NotificationCenter.default.post(
          name: UIApplication.didReceiveMemoryWarningNotification, object: nil)
      #else
        player.relieveMemoryPressure()
      #endif
      #expect(!player.prefersPictureReserve)
    }

    @Test func mixedPressureAndReleaseOrder() throws {
      // The reference keeps a strong list of actual owners and a separate
      // history of grants since the last ready signal. Releasing a surface
      // out of order must affect only the first of those two accounts.
      for seed in 0..<128 {
        var state = UInt64(seed)
        func draw(_ count: Int) -> Int {
          state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
          return Int(state >> 32) % count
        }
        var reserve = MacPictureReserve()
        var owners: [CVPixelBuffer] = []
        var grants = 0
        for step in 0..<128 {
          switch draw(12) {
          case 0:
            grants = 0
            reserve.endBackpressure()
          case 1...3:
            if !owners.isEmpty { owners.remove(at: draw(owners.count)) }
          default:
            let pixels = try image()
            let valid = draw(5) != 0
            let lead = valid ? Double(draw(225) + 1) / 1000 : 0.226
            let expected = valid && owners.count < 12 && grants < 8
            let admitted = reserve.admit(pixels, duration: 1 / 60, lead: lead)
            try #require(admitted == expected, "seed \(seed) step \(step)")
            if admitted {
              owners.append(pixels)
              grants += 1
            }
          }
          try #require(reserve.count == grants && reserve.outstanding == owners.count)
        }
        owners.removeAll()
        #expect(reserve.outstanding == 0 && reserve.heldBytes == 0)
      }
    }
  }
#endif
