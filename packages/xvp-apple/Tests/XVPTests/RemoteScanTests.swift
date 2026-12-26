#if os(tvOS)
  import Testing
  import XVP

  struct RemoteScanTests {
    @Test func configuredMovesSurviveInvalidWindowsAndFocusLoss() {
      for interval in XVPRemoteScan.Interval.allCases {
        var scan = XVPRemoteScan(interval: interval, accelerates: false)
        let expected = 500 + Double(interval.rawValue)
        for _ in 0..<12 {
          #expect(scan.move(.forward, from: 500, in: 60...1200, paused: true) == expected)
        }
        #expect(scan.move(.forward, from: 500, in: 60...60, paused: true) == nil)
        scan.reset()
        #expect(scan.move(.forward, from: 500, in: 60...1200, paused: true) == expected)
        var fast = XVPRemoteScan(interval: interval)
        let now = ContinuousClock.now
        for _ in 0..<8 { _ = fast.move(.forward, from: 500, in: 0...1200, paused: false, at: now) }
        #expect(fast.move(.forward, from: 500, in: 0...1200, paused: false, at: now) == 560)
        fast.reset()
        #expect(fast.move(.forward, from: 500, in: 0...1200, paused: false, at: now) == expected)
      }
    }

    @Test func accelerationAndReset() {
      var scan = XVPRemoteScan()
      var time = ContinuousClock.now
      func step(_ input: XVPRemoteScan.Direction = .forward) -> Double? {
        defer { time += .milliseconds(100) }
        return scan.move(input, from: 500, in: 60...1200, paused: true, at: time)
      }
      #expect((0..<9).map { _ in step() } == [510, 510, 510, 530, 530, 530, 530, 560, 560])
      #expect(step(.backward) == 490)
      #expect(step() == 510)
      _ = step()
      _ = step()
      time += .milliseconds(300)
      #expect(step() == 510)
      #expect(step() == 510)
      #expect(step() == 510)
      time -= .seconds(2)
      #expect(step() == 510)
    }

    @Test func dvrAndPausedEndpoints() {
      var scan = XVPRemoteScan()
      for _ in 0..<12 {
        #expect(scan.move(.forward, from: 50, in: 60...120, paused: false) == 70)
      }
      #expect(scan.move(.forward, from: 114, in: 60...120, paused: false) == 120)
      #expect(scan.move(.forward, from: 114, in: 60...120, paused: true) == 119.95)
      #expect(scan.move(.backward, from: 65, in: 60...120, paused: true) == 60)
      // Compare with the end minus its guard. The nearest Double to the
      // decimal literal 0.09 is one representable step below that result.
      #expect(scan.move(.forward, from: 0, in: 0...0.1, paused: true) == 0.1 - 0.01)
      #expect(scan.move(.forward, from: 0, in: 0...0.3125, paused: true) == 0.28125)
      #expect(scan.move(.forward, from: 0, in: 0...0, paused: true) == nil)
      #expect(scan.move(.forward, from: .infinity, in: 0...1, paused: true) == nil)
    }
  }
#endif
