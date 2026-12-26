import AVFoundation
import Testing

@testable import XVP

struct DisplayTimingTests {
  @Test func rateHintsPreserveIntegralMultiples() {
    for (source, speed, expected): (Float, Float, Float) in [
      (24, 1, 48), (24, 1.25, 60), (25, 1, 50), (30, 2, 60), (50, 1, 50), (60, 2, 120),
      (24000 / 1001, 1, 48000 / 1001), (30000 / 1001, 0.5, 45000 / 1001),
    ] {
      let actual = XVPDisplayTiming.preference(source, speed: speed)
      #expect(abs((actual ?? 0) - expected) < 0.0001)
    }
    #expect(XVPDisplayTiming.preference(0, speed: 1) == nil)
    #expect(XVPDisplayTiming.preference(.nan, speed: 1) == nil)
    #expect(XVPDisplayTiming.preference(60, speed: 0) == nil)
  }

  @Test func callbackTimingIncludesGapsAndRejectsDuplicateReadings() throws {
    var timing = XVPDisplayTiming()
    timing.record(10)
    #expect(timing.observedHz == nil)
    for time in [10.0, 9, .nan, .infinity, 10.02, 10.04, 10.1] { timing.record(time) }
    #expect(timing.callbacks == 4)
    let observed = try #require(timing.observedHz)
    #expect(abs(observed - 30) < 0.000001)
    #expect(abs(timing.longestInterval - 0.06) < 0.000001)
  }

  @Test @MainActor func hintLifetime() {
    let link = DisplayPump(layer: AVSampleBufferDisplayLayer()) {}
    defer { link.stop() }
    link.setHint(source: 24, preferred: 48)
    #expect(link.timing?.sourceFPS == 24)
    link.setHint(source: 24, preferred: 60)
    #expect(link.timing?.preferredHz == 60)
    link.setHint(source: 0, preferred: nil)
    #expect(link.timing == nil)
  }
}
