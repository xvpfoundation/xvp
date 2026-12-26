import XCTest

@MainActor
final class InputTests: XCTestCase {
  func testOriginalClient() throws {
    let app = XCUIApplication()
    app.launch()
    defer { app.terminate() }
    let start = app.buttons["Play media"]
    let pause = app.buttons["Pause media"]
    let mute = app.buttons["Mute"]
    let muted = app.buttons["Unmute"]
    let clock = app.staticTexts.matching(NSPredicate(format: "label ENDSWITH ' / 1:00'")).firstMatch
    guard clock.waitForExistence(timeout: 10), start.isHittable else {
      return XCTFail("Bundled item did not open paused")
    }
    XCTAssertEqual(clock.label, "0:00 / 1:00")
    if !muted.exists { mute.tap() }
    guard muted.waitForExistence(timeout: 3) else { return XCTFail("Could not mute playback") }
    start.tap()
    let progress = app.staticTexts["0:02 / 1:00"]
    XCTAssertTrue(progress.waitForExistence(timeout: 6))
    pause.tap()
    XCTAssertTrue(start.waitForExistence(timeout: 3))
    XCTAssertTrue(app.staticTexts["Paused"].waitForExistence(timeout: 3))
    let stopped = clock.label
    XCTAssertNotEqual(stopped, "0:00 / 1:00")
    XCTAssertTrue(muted.exists)
    start.tap()
    XCTAssertTrue(app.staticTexts["0:04 / 1:00"].waitForExistence(timeout: 6))
    pause.tap()
    XCTAssertTrue(start.waitForExistence(timeout: 3))
    print("XVP ORIGINAL CLIENT paused=\(stopped) resumed=\(clock.label)")
  }
}
