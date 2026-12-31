import AppKit
import SwiftUI
import Testing

@testable import MacUI

@Suite(.serialized) struct AboutTests {
  @Test(arguments: LayoutDirection.allCases)
  func librarySearchStaysPutWhenThereAreNoResults(_ direction: LayoutDirection) throws {
    _ = NSApplication.shared
    let panel = NSPanel(
      contentRect: NSRect(x: 0, y: 0, width: 824, height: 380),
      styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    panel.isReleasedWhenClosed = false
    defer { panel.close() }
    func searchFrame(_ notices: [LibraryNotice]) throws -> CGRect {
      let host = NSHostingView(
        rootView: LibraryNotices(notices: notices)
          .environment(\.accessibilityEnabled, true)
          .environment(\.layoutDirection, direction))
      panel.contentView = host
      host.layoutSubtreeIfNeeded()
      let elements = (host.accessibilityChildren() ?? []).map { $0 as AnyObject }
      return try #require(
        elements.first { $0.accessibilityRole?() == .textField }?.accessibilityFrame?())
    }
    let full = try searchFrame([LibraryNotice(name: "Library", text: "Notice")])
    let empty = try searchFrame([])
    #expect(!full.isEmpty)
    #expect(empty == full)
  }

  @Test func acknowledgmentsKeepEveryLicenseAndSearchByLibrary() async throws {
    let files = FileManager.default
    let folder = files.temporaryDirectory.appending(path: UUID().uuidString)
    let library = folder.appending(path: "video-1.0")
    try files.createDirectory(at: library, withIntermediateDirectories: true)
    defer { try? files.removeItem(at: folder) }
    try "First".write(to: library.appending(path: "COPYING"), atomically: true, encoding: .utf8)
    try "Second".write(to: library.appending(path: "NOTICE"), atomically: true, encoding: .utf8)
    let rust = "Notices\n\na-b 1.0.0 (MIT)\n\nOne\n\nTwo\n\nxyz 2.0.1 (MIT OR Apache-2.0)\n\nThree"
    try rust.write(to: folder.appending(path: "Rust.txt"), atomically: true, encoding: .utf8)
    try "XVP".write(to: folder.appending(path: "XVP.txt"), atomically: true, encoding: .utf8)
    let notices = try await LibraryNotice.read(in: folder)
    #expect(notices.map(\.name) == ["a-b 1.0.0", "video-1.0", "xyz 2.0.1"])
    #expect(notices.filter { $0.matches("  ViDEo ") }.map(\.text) == ["First\n\nSecond"])
    #expect(notices.filter { $0.matches("unknown") }.isEmpty)
    #expect(notices.filter { $0.matches(" ") }.count == 3)
    #expect(notices.first?.text.contains("One\n\nTwo") == true)
    #expect(notices.last?.text.hasSuffix("Three") == true)
    #expect(notices.filter { $0.name != "video-1.0" }.map(\.text).joined() == rust)
  }

  @Test func websiteOpensTheMacPage() {
    #expect(AboutView.website.absoluteString == "https://xvpfoundation.com/platforms/macos/")
  }

  @Test func socialLinksPointToTheFoundationAndHaveArtwork() throws {
    let profiles = AboutView.profiles
    #expect(
      profiles.map(\.url.absoluteString) == [
        "https://x.com/xvpfoundation", "https://www.linkedin.com/company/xvpfoundation/",
        "https://instagram.com/xvpfoundation",
      ])
    for profile in profiles {
      let icon = try #require(profile.icon)
      #expect(icon.isValid && icon.size.width == icon.size.height)
      #expect(!String(localized: profile.name).isEmpty)
    }
  }

  @Test func aboutOpensOnceAndClosesIndependently() throws {
    _ = NSApplication.shared
    let windows = Windows()
    let title = String(localized: .macAboutXvp)
    func panels() -> [NSWindow] { NSApp.windows.filter { $0.isVisible && $0.title == title } }
    defer { windows.close(.about) }
    for _ in 0..<3 {
      windows.show(.about)
      let window = try #require(panels().first)
      windows.show(.about)
      #expect(panels() == [window])
      #expect(!window.isRestorable && window.tabbingMode == .disallowed)
      #expect(!window.styleMask.contains(.resizable))
      #expect(window.frame.width <= 440 && window.frame.height <= 540)
      windows.close(.about)
      #expect(panels().isEmpty)
    }
  }

  @Test func versionAndProblemReportUseTheRunningBuild() throws {
    let build = "42 & 7"
    let version = try #require(
      AboutView.version(in: ["CFBundleShortVersionString": "1.2.3", "CFBundleVersion": build]))
    #expect(version == "1.2.3 (42 & 7)")
    #expect(AboutView.version(in: ["CFBundleShortVersionString": "1.2.3"]) == "1.2.3")
    #expect(AboutView.version(in: [:]) == nil)
    let pasteboard = NSPasteboard.withUniqueName()
    defer { pasteboard.releaseGlobally() }
    #expect(AboutView.copy(version, to: pasteboard))
    #expect(pasteboard.string(forType: .string) == "XVP " + version)
    let report = AboutView.report(version: version)
    #expect(report.host == "github.com" && report.path == "/xvpfoundation/xvp/issues/new")
    let items = try #require(URLComponents(url: report, resolvingAgainstBaseURL: false)?.queryItems)
    #expect(items.map(\.name) == ["template", "title"])
    #expect(items.first?.value == "problem.yml")
    #expect(items.last?.value?.contains(version) == true)
  }
}
