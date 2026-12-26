import AVFoundation
import AppKit
import CoreImage

@testable import XVP

@MainActor
func recoverStampedWindow(_ file: String, hardware: Bool) async throws {
  func unwrap<T>(_ value: T?, line: Int = #line) throws -> T {
    guard let value else { throw Invalid("Missing recovery value at line \(line)") }
    return value
  }
  func verify(_ check: Bool, line: Int = #line) throws {
    guard check else { throw Invalid("Recovery assertion failed at line \(line)") }
  }
  func wait(_ player: XVPPlayer, until condition: () -> Bool) async throws {
    let end = ContinuousClock.now + .seconds(4)
    while !condition() {
      if let error = player.error { throw error }
      guard ContinuousClock.now < end else { throw Invalid("Recovery timeout") }
      try await Task.sleep(for: .milliseconds(10))
    }
  }
  let screen = try unwrap(NSScreen.screens.first)
  let player = XVPPlayer()
  player.isMuted = true
  player.prefersPictureReserve = true
  var options = XVPOptions()
  options.hardware = hardware
  let view = SampleView.Surface(frame: NSRect(x: 0, y: 0, width: 352, height: 288))
  view.wantsLayer = true
  let window = NSWindow(
    contentRect: view.bounds, styleMask: [.titled], backing: .buffered, defer: false)
  window.isReleasedWhenClosed = false
  window.hidesOnDeactivate = false
  window.level = .floating
  window.title = "XVP · Paused seek recovery"
  window.contentView = view
  window.setFrameTopLeftPoint(
    NSPoint(x: screen.visibleFrame.maxX - 370, y: screen.visibleFrame.maxY - 20))
  defer {
    window.delegate = nil
    view.attach(nil)
    window.close()
    player.close()
  }
  try await player.open(URL(filePath: file), decoding: .software, options: options)
  let output = try unwrap(player.software)
  view.attach(output.layer)
  let initial = WindowVisibility(requireDisplay: true)
  window.delegate = initial
  window.orderFrontRegardless()
  try await initial.begin(window)
  player.play()
  try await wait(player) {
    output.reservedSurfaces > 0 && player.progress.displayReady && player.currentTime > 0.25
  }
  try initial.check(window)
  try verify(player.progress.usesVideoToolbox == hardware)
  player.pause()
  window.orderOut(nil)
  try await wait(player) { !window.occlusionState.contains(.visible) }
  try await player.seek(to: 1.5)
  try await player.seek(to: 0.5)
  try verify(!player.wantsPlayback)
  let restored = WindowVisibility(requireDisplay: true)
  window.delegate = restored
  window.orderFrontRegardless()
  try await restored.begin(window)
  // Check the public snapshot immediately, then independently read
  // the sample renderer after allowing time for a display refresh.
  func check(_ expected: Int) async throws {
    let captured = try stamp(await player.snapshot())
    try await Task.sleep(for: .milliseconds(100))
    try restored.check(window)
    let pixels = try unwrap(output.layer.sampleBufferRenderer.displayedPixelBuffer())
    let image = await ThumbnailContext.render(
      CIImage(cvPixelBuffer: pixels), maximumSize: 176)
    let shown = try stamp(image)
    try verify(player.state == .paused && player.software === output)
    try verify(output.progress.usesVideoToolbox == hardware)
    print(
      "XVP restored VT=\(hardware) expected=\(expected) snapshot=\(captured) layer=\(shown)")
    try verify(shown == expected && captured == expected)
  }
  try await check(30)
  try verify(try await player.stepForward() != nil)
  try await check(31)
  try verify(try await player.stepBackward() != nil)
  try await check(30)
  player.relieveMemoryPressure()
  try await player.seek(to: 1.75)
  try await check(105)
  try await player.shutdown()
}
