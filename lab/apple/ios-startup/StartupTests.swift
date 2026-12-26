import XCTest

@MainActor
final class StartupTests: XCTestCase {
  func testFirstVisibleMarker() throws {
    for loaded in [false, true] {
      for path in loaded ? ["native", "reader", "plain"] : ["plain", "reader", "native"] {
        try measureOpen(path: path, loaded: loaded)
      }
    }
  }

  private func measureOpen(path: String, loaded: Bool) throws {
    let app = XCUIApplication()
    app.launchEnvironment["XVP_STARTUP_PATH"] = path
    app.launchEnvironment["XVP_STARTUP_LOAD"] = loaded ? "1" : "0"
    app.launch()
    defer { app.terminate() }
    let button = app.buttons["Begin"]
    XCTAssertTrue(button.waitForExistence(timeout: 10))
    XCTAssertFalse(try marker(XCUIScreen.main.screenshot()))
    button.tap()
    let clock = ProcessInfo.processInfo
    let deadline = clock.systemUptime + 5
    var previous = 0.0
    var samples = 0
    while clock.systemUptime < deadline {
      let before = clock.systemUptime
      let image = XCUIScreen.main.screenshot()
      let after = clock.systemUptime
      samples += 1
      if try marker(image) {
        let start = try XCTUnwrap(Double(app.staticTexts["result"].label))
        let lower = max(0, previous - start) * 1000
        let upper = (after - start) * 1000
        let usage = app.staticTexts["cpu"]
        XCTAssertTrue(usage.waitForExistence(timeout: 3))
        let cores = try XCTUnwrap(Double(usage.label))
        if loaded { XCTAssertGreaterThan(cores, 1.0) }
        print(
          "XVP FIRST path=\(path) load=\(loaded) lowerMs=\(lower) upperMs=\(upper) samples=\(samples) cores=\(cores)"
        )
        XCTAssertGreaterThan(upper, lower)
        XCTAssertLessThan(upper, 3000)
        return
      }
      previous = before
    }
    XCTFail("No marker for \(path) load=\(loaded) result=\(app.staticTexts["result"].label)")
  }

  // Inspect the composited simulator screen. Require both contrasting patches
  // on consecutive scan lines, keeping the button and status outside the ROI.
  private func marker(_ screenshot: XCUIScreenshot) throws -> Bool {
    let image = try XCTUnwrap(screenshot.image.cgImage)
    let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
    var bytes = [UInt8](repeating: 0, count: 20 * 20 * 4)
    return try bytes.withUnsafeMutableBytes { data in
      let context = try XCTUnwrap(
        CGContext(
          data: data.baseAddress, width: 20, height: 20, bitsPerComponent: 8, bytesPerRow: 80,
          space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      context.draw(image, in: CGRect(x: 0, y: 0, width: 20, height: 20))
      for row in [9, 10] {
        let left = row * 80 + 20
        let right = row * 80 + 60
        guard data[left] > 170, data[left + 1] < 80, data[left + 2] < 80,
          data[right] < 80, data[right + 1] < 80, data[right + 2] > 170
        else { return false }
      }
      return true
    }
  }
}
