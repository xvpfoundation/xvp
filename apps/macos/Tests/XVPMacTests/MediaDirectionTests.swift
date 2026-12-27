import AppKit
import SwiftUI
import Testing

@testable import MacUI

@Suite(.serialized) struct MediaDirectionTests {
  @Test(arguments: LayoutDirection.allCases)
  func controllerFollowsPointer(_ direction: LayoutDirection) async throws {
    _ = NSApplication.shared
    let suite = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: suite))
    defer { store.removePersistentDomain(forName: suite) }
    let preferences = Preferences(store: store)
    preferences.controllerPlace = CGPoint(x: 0.5, y: 0.5)
    let session = Session(preferences: preferences, isPrivate: true)
    session.chrome.hold(.keyboard, true)
    let window = NSWindow(
      contentRect: CGRect(x: 0, y: 0, width: 1160, height: 520),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    let view = NSHostingView(
      rootView: ControllerLayer(session: session).environment(\.layoutDirection, direction))
    view.sizingOptions = []
    window.contentView = view
    window.center()
    window.makeKeyAndOrderFront(nil)
    for panel in [false, true] {
      session.panel = panel ? .subtitles : nil
      try await Task.sleep(for: .milliseconds(480))
      let start = try #require(session.controlsFrame)
      let sidebar = panel ? PanelLayer.width : 0
      let available = view.bounds.width - sidebar
      let origin = direction == .rightToLeft ? sidebar : 0
      #expect(abs(start.midX - (origin + available / 2)) < 1)
      let travelX = available - start.width - 2 * Layout.margin
      let travelY = view.bounds.height - start.height - 2 * Layout.margin
      // A drag is saved as a fraction of the available space.
      preferences.controllerPlace = CGPoint(x: 0.5 + 70 / travelX, y: 0.5 - 30 / travelY)
      try await Task.sleep(for: .milliseconds(100))
      let end = try #require(session.controlsFrame)
      #expect(abs(end.midX - start.midX - 70) < 1)
      #expect(abs(end.midY - start.midY + 30) < 1)
      for edge: CGFloat in [0, 1] {
        preferences.controllerPlace = CGPoint(x: edge, y: 0.5)
        try await Task.sleep(for: .milliseconds(100))
        let frame = try #require(session.controlsFrame)
        #expect(abs(frame.minX - (origin + Layout.margin + edge * travelX)) < 1)
      }
      preferences.controllerPlace = CGPoint(x: 0.5, y: 0.5)
    }
    session.player.previewTime = 12
    window.contentView = nil
    try await Task.sleep(for: .milliseconds(100))
    #expect(session.player.previewTime == nil)
  }
}
