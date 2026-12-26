import XCTest

/// Plays the bundled film with the remote and nothing else.
@MainActor final class RemoteTests: XCTestCase {
  private let remote = XCUIRemote.shared
  private var app: XCUIApplication!

  override func setUp() async throws {
    continueAfterFailure = false
    app = XCUIApplication()
    app.launch()
    let play = app.buttons["xvp.library.play"]
    XCTAssertTrue(play.wait(for: \.hasFocus, toEqual: true, timeout: 10))
    remote.press(.select)
    XCTAssertTrue(timeline.wait(for: \.hasFocus, toEqual: true, timeout: 10))
    XCTAssertTrue(timeline.wait(for: \.label, toEqual: "Pause", timeout: 5))
  }

  override func tearDown() async throws { app.terminate() }

  private var timeline: XCUIElement { app.buttons["xvp.timeline"] }

  /// Seconds from a value such as "0:12 of 0:40".
  private func position() throws -> Int {
    let value = try XCTUnwrap(timeline.value as? String)
    let time = try XCTUnwrap(value.split(separator: " ").first)
    return time.split(separator: ":").compactMap { Int($0) }.reduce(0) { $0 * 60 + $1 }
  }

  private func pause() {
    remote.press(.playPause)
    XCTAssertTrue(timeline.wait(for: \.label, toEqual: "Play", timeout: 5))
  }

  func testThePictureMoves() throws {
    var first: Data?
    for _ in 0..<20 {
      Thread.sleep(forTimeInterval: 0.5)
      let picture = try brightness(XCUIScreen.main.screenshot())
      guard Int(picture.max() ?? 0) - Int(picture.min() ?? 0) > 30 else { continue }
      if let first {
        let changed = zip(first, picture).count { abs(Int($0) - Int($1)) > 12 }
        if changed > picture.count / 20 { return }
      } else {
        first = picture
      }
    }
    XCTFail("The film did not show two different pictures.")
  }

  /// The upper half of the screen in gray, where no controls are.
  private func brightness(_ screenshot: XCUIScreenshot) throws -> Data {
    let screen = try XCTUnwrap(screenshot.image.cgImage)
    let half = try XCTUnwrap(
      screen.cropping(
        to: CGRect(x: 0, y: screen.height / 8, width: screen.width, height: screen.height / 2)))
    let context = try XCTUnwrap(
      CGContext(
        data: nil, width: 64, height: 18, bitsPerComponent: 8, bytesPerRow: 64,
        space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue))
    context.draw(half, in: CGRect(x: 0, y: 0, width: 64, height: 18))
    return Data(bytes: try XCTUnwrap(context.data), count: 64 * 18)
  }

  private func expectPosition(_ time: Int) {
    let isThere = NSPredicate { [self] _, _ in (try? position()) == time }
    wait(for: [expectation(for: isThere, evaluatedWith: nil)], timeout: 5)
  }

  func testLeftAndRightLookForAPlaceInAPausedFilm() throws {
    pause()
    let start = try position()
    remote.press(.right)
    expectPosition(start + 10)
    remote.press(.right)
    expectPosition(start + 20)
    remote.press(.left)
    expectPosition(start + 10)
    XCTAssertEqual(timeline.label, "Play")
    // The menus below cannot take the focus away from it.
    remote.press(.down)
    XCTAssertTrue(timeline.hasFocus)
    // Back goes back to where the film stands, and does not leave it.
    remote.press(.menu)
    expectPosition(start)
    XCTAssertTrue(timeline.isEnabled)
  }

  func testSelectPlaysFromThePlaceThatWasFound() throws {
    pause()
    let start = try position()
    remote.press(.right)
    expectPosition(start + 10)
    remote.press(.select)
    XCTAssertTrue(timeline.wait(for: \.label, toEqual: "Pause", timeout: 5))
    XCTAssertGreaterThanOrEqual(try position(), start + 10)
    pause()
    remote.press(.left)
    remote.press(.playPause)
    XCTAssertTrue(timeline.wait(for: \.label, toEqual: "Pause", timeout: 5))
    XCTAssertLessThan(try position(), start + 10)
  }

  func testControlsGoWhileItPlaysAndComeBack() {
    // Back takes the controls away first, and only then the film.
    remote.press(.menu)
    XCTAssertTrue(timeline.wait(for: \.isEnabled, toEqual: false, timeout: 5))
    remote.press(.playPause)
    XCTAssertTrue(timeline.wait(for: \.isEnabled, toEqual: true, timeout: 5))
    XCTAssertEqual(timeline.label, "Play")
    XCTAssertTrue(timeline.wait(for: \.hasFocus, toEqual: true, timeout: 5))
  }

  func testBackTakesTheControlsFromAPausedFilmAndThenLeavesIt() {
    pause()
    remote.press(.menu)
    XCTAssertTrue(timeline.wait(for: \.isEnabled, toEqual: false, timeout: 5))
    remote.press(.menu)
    XCTAssertTrue(app.buttons["xvp.library.play"].waitForExistence(timeout: 5))
    XCTAssertTrue(timeline.waitForNonExistence(timeout: 5))
  }

  /// Needs `TEST_RUNNER_XVP_BREAK_URL`, the address of a stream with a break in its first
  /// seconds that a viewer can skip.
  func testTheRemoteStillWorksAfterASkippedBreak() throws {
    guard let address = ProcessInfo.processInfo.environment["XVP_BREAK_URL"] else {
      throw XCTSkip("Name a stream with a break in TEST_RUNNER_XVP_BREAK_URL.")
    }
    app.terminate()
    app.launchArguments = ["-recent", address]
    app.launch()
    XCTAssertTrue(
      app.buttons["xvp.library.play"].wait(for: \.hasFocus, toEqual: true, timeout: 10))
    remote.press(.down)
    remote.press(.select)
    let skip = app.buttons["xvp.skipInterstitial"]
    XCTAssertTrue(skip.wait(for: \.isEnabled, toEqual: true, timeout: 30))
    remote.press(.right)
    XCTAssertTrue(skip.wait(for: \.hasFocus, toEqual: true, timeout: 5))
    remote.press(.select)
    XCTAssertTrue(skip.waitForNonExistence(timeout: 5))
    XCTAssertTrue(timeline.wait(for: \.hasFocus, toEqual: true, timeout: 5))
    pause()
    let start = try position()
    remote.press(.right)
    expectPosition(start + 10)
  }
}
