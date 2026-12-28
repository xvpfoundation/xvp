import AppKit
import SwiftUI
import Testing
import XVP

@testable import MacUI

@Suite(.serialized) struct SidebarTests {
  @Test(arguments: LayoutDirection.allCases)
  func sidebarRowsStayInPlace(_ direction: LayoutDirection) async throws {
    _ = NSApplication.shared
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let session = Session(preferences: Preferences(store: store), isPrivate: true)
    let window = NSWindow(
      contentRect: CGRect(x: 0, y: 0, width: 900, height: 610),
      styleMask: [.titled], backing: .buffered, defer: false)
    window.isReleasedWhenClosed = false
    defer { window.close() }
    var heights: [CGFloat] = []
    @ViewBuilder func content(_ panel: Session.Panel) -> some View {
      switch panel {
      case .video: VideoPanel(session: session)
      case .audio: AudioPanel(session: session)
      default: SubtitlePanel(session: session)
      }
    }
    for panel in [Session.Panel.video, .audio, .subtitles] {
      heights = []
      let view = NSHostingView(
        rootView: content(panel)
          .fixedSize(horizontal: false, vertical: true)
          .onGeometryChange(for: CGFloat.self, of: { $0.size.height }) { heights.append($0) }
          .frame(width: PanelLayer.width - Layout.margin)
          .environment(\.layoutDirection, direction))
      view.sizingOptions = []
      window.contentView = view
      window.center()
      window.makeKeyAndOrderFront(nil)
      try await Task.sleep(for: .milliseconds(260))
      session.downloadingCaptions = true
      session.picture.isMirrored = true
      session.preferences.subtitles.followsSystem.toggle()
      session.player.rate = 1.5
      session.player.subtitleDelay = 0.1
      try await Task.sleep(for: .milliseconds(80))
      session.downloadingCaptions = false
      session.picture.isMirrored = false
      session.preferences.subtitles.followsSystem.toggle()
      session.player.rate = 1
      session.player.subtitleDelay = 0
      try await Task.sleep(for: .milliseconds(80))
      #expect(Set(heights).count == 1, "\(panel) \(heights)")
      window.contentView = nil
    }
  }

  @Test(arguments: LayoutDirection.allCases)
  func outputChangesKeepTheirSpace(_ direction: LayoutDirection) async throws {
    _ = NSApplication.shared
    let outputs = try await XVPMacAudioOutput.choices()
    func height(switching: Bool) -> CGFloat {
      let control = AudioOutputControl(
        current: nil, outputs: outputs, isSwitching: switching, choose: { _ in }
      )
      .controlSize(.small)
      .frame(width: 276)
      .environment(\.layoutDirection, direction)
      return NSHostingView(rootView: control).fittingSize.height
    }
    let idle = height(switching: false)
    #expect(idle > 0)
    #expect(height(switching: true) == idle)
  }

  @Test func selectingTheCurrentOutputDoesNothing() async throws {
    let outputs = try await XVPMacAudioOutput.choices()
    var selections: [XVPMacAudioOutput?] = []
    let system = AudioOutputControl(current: nil, outputs: outputs, isSwitching: false) {
      selections.append($0)
    }
    system.selection.wrappedValue = nil
    #expect(selections.isEmpty)
    if let speaker = outputs.first {
      let device = AudioOutputControl(current: speaker, outputs: outputs, isSwitching: false) {
        selections.append($0)
      }
      system.selection.wrappedValue = speaker.id
      device.selection.wrappedValue = speaker.id
      device.selection.wrappedValue = nil
      #expect(selections == [speaker, nil])
    }
  }
}
