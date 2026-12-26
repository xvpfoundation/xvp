import XCTest

/// Uses the iPhone player as a person does, by touch and with a keyboard.
@MainActor final class InputTests: XCTestCase {
  private var app: XCUIApplication!

  override func setUp() async throws {
    continueAfterFailure = false
    app = XCUIApplication()
    app.launchArguments = ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
    app.launch()
  }

  override func tearDown() async throws { app.terminate() }

  private var timeline: XCUIElement { app.sliders["Playback position"] }
  private func button(_ label: String) -> XCUIElement { app.buttons[label].firstMatch }

  /// Open the film that comes with the app, and pause it so that the controls stay.
  private func openFilm() throws {
    // It is the first film of the list, whether it was played before or not.
    let film = app.buttons.matching(NSPredicate(format: "label CONTAINS[c] 'night'")).firstMatch
    XCTAssertTrue(film.waitForExistence(timeout: 10))
    film.tap()
    XCTAssertTrue(button("Pause").waitForExistence(timeout: 10))
    pause()
    let start = timeline.coordinate(withNormalizedOffset: CGVector(dx: 0, dy: 0.5))
    start.tap()
    try expect(0)
  }

  private func pause() {
    if !button("Pause").isHittable { app.tap() }
    button("Pause").tap()
    XCTAssertTrue(button("Play").waitForExistence(timeout: 3))
  }

  /// Seconds from a value such as "0:12 of 1:00".
  private func position() throws -> Int {
    let value = try XCTUnwrap(timeline.value as? String)
    let time = try XCTUnwrap(value.split(separator: " ").first)
    return time.split(separator: ":").compactMap { Int($0) }.reduce(0) { $0 * 60 + $1 }
  }

  private func expect(_ seconds: Int, within tolerance: Int = 0) throws {
    let end = ProcessInfo.processInfo.systemUptime + 4
    while ProcessInfo.processInfo.systemUptime < end {
      if abs(try position() - seconds) <= tolerance { return }
      Thread.sleep(forTimeInterval: 0.1)
    }
    XCTAssertEqual(try position(), seconds)
  }

  func testTimeline() throws {
    try openFilm()
    timeline.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5)).tap()
    try expect(30, within: 1)
    XCTAssertTrue(button("Play").exists, "A paused film stays paused")
    button("Forward 10 seconds").tap()
    try expect(40, within: 1)
    button("Back 10 seconds").tap()
    try expect(30, within: 1)
  }

  func testKeyboard() throws {
    try openFilm()
    app.typeKey(.rightArrow, modifierFlags: [])
    try expect(5)
    app.typeKey(.rightArrow, modifierFlags: [])
    try expect(10)
    app.typeKey(.leftArrow, modifierFlags: [])
    try expect(5)
    app.typeKey(" ", modifierFlags: [])
    XCTAssertTrue(button("Pause").waitForExistence(timeout: 3))
    app.typeKey(" ", modifierFlags: [])
    XCTAssertTrue(button("Play").waitForExistence(timeout: 3))
    app.typeKey("m", modifierFlags: [])
    XCTAssertTrue(button("Unmute").waitForExistence(timeout: 3))
  }

  func testControlsHide() throws {
    try openFilm()
    button("Play").tap()
    XCTAssertTrue(button("Pause").waitForExistence(timeout: 3))
    let hidden = XCTNSPredicateExpectation(
      predicate: NSPredicate(format: "isHittable == false"), object: button("Pause"))
    XCTAssertEqual(XCTWaiter.wait(for: [hidden], timeout: 6), .completed)
    app.tap()
    XCTAssertTrue(button("Pause").isHittable)
  }

  func testSoundGoesOnInTheBackground() throws {
    try openFilm()
    button("Mute").tap()
    let first = try position()
    button("Play").tap()
    let start = ProcessInfo.processInfo.systemUptime
    XCUIDevice.shared.press(.home)
    XCTAssertTrue(app.wait(for: .runningBackground, timeout: 3))
    Thread.sleep(forTimeInterval: 8)
    XCTAssertEqual(app.state, .runningBackground)
    app.activate()
    let played = Double(try position() - first)
    XCTAssertEqual(played, ProcessInfo.processInfo.systemUptime - start, accuracy: 2)
  }

  func testAccessibility() throws {
    try openFilm()
    try app.performAccessibilityAudit()
  }

  func testAddress() throws {
    app.buttons["Open address"].tap()
    let field = app.textFields.firstMatch
    XCTAssertTrue(field.waitForExistence(timeout: 3))
    let open = app.navigationBars.buttons["Open"]
    XCTAssertFalse(open.isEnabled)
    field.typeText("https://name:password@example.com/film.mp4")
    XCTAssertFalse(open.isEnabled, "An address must not carry a password")
  }
}
