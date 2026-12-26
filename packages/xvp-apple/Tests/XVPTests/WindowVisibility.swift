#if os(macOS)
  import AppKit
  import CoreGraphics

  @MainActor
  final class WindowVisibility: NSObject, NSWindowDelegate {
    let requireDisplay: Bool
    struct Obstruction: Error, CustomStringConvertible {
      let description: String
    }
    private(set) var checks = 0
    private let start = ContinuousClock.now
    private var monitoring = false
    private var occluded = false
    private var changes = 0

    init(requireDisplay: Bool) { self.requireDisplay = requireDisplay }

    var mode: String { requireDisplay ? "display" : "AppKit smoke" }

    func windowDidChangeOcclusionState(_ notification: Notification) {
      guard let window = notification.object as? NSWindow else { return }
      let visible = window.occlusionState.contains(.visible)
      changes += 1
      if monitoring && !visible { occluded = true }
      print(
        "XVP Mac \(mode) occlusion change=\(changes) visible=\(visible) at \(start.duration(to: .now))"
      )
    }

    private func obstruction(_ window: NSWindow) -> String? {
      guard let session = CGSessionCopyCurrentDictionary() as? [String: Any],
        session[kCGSessionOnConsoleKey] as? Bool == true,
        session[kCGSessionLoginDoneKey] as? Bool == true
      else { return "no active console session" }
      // Some WindowServer versions also report a lock flag. Its absence
      // cannot establish visibility, so always check the display and window.
      if session["CGSSessionScreenIsLocked"] as? Bool == true { return "desktop locked" }
      guard let screen = window.screen,
        let display = screen.deviceDescription[NSDeviceDescriptionKey("NSScreenNumber")]
          as? CGDirectDisplayID,
        CGDisplayIsActive(display) != 0, CGDisplayIsAsleep(display) == 0
      else { return "no active, awake display" }
      guard window.isVisible, window.isOnActiveSpace, window.occlusionState.contains(.visible)
      else { return "window occluded or outside the active Space" }
      // A sliver of the title bar can be enough for AppKit's visible bit.
      let video = window.contentRect(forFrameRect: window.frame)
      let center = NSPoint(x: video.midX, y: video.midY)
      guard screen.frame.contains(center),
        NSWindow.windowNumber(at: center, belowWindowWithWindowNumber: 0) == window.windowNumber
      else { return "center of playback window covered" }
      return nil
    }

    func begin(_ window: NSWindow) async throws {
      // Let AppKit order the new window before measuring playback startup.
      let deadline = ContinuousClock.now + .seconds(2)
      while requireDisplay && obstruction(window) != nil && ContinuousClock.now < deadline {
        try await Task.sleep(for: .milliseconds(50))
      }
      monitoring = true
      print("XVP Mac \(mode) visibility=\(obstruction(window) ?? "visible")")
      try check(window)
    }

    func check(_ window: NSWindow) throws {
      guard requireDisplay else { return }
      let failure = occluded ? "window became occluded" : obstruction(window)
      if let failure { throw Obstruction(description: failure) }
      checks += 1
    }
  }
#endif
