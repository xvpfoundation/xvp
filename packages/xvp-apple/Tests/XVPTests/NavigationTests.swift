import Foundation
import Testing

@testable import XVP

extension PlayerTests {
  @Test func bookmarkArchiveValidation() throws {
    let edition = UUID()
    var list = try XVPBookmarks(mediaID: edition, duration: 90)
    for n in (0..<64).reversed() { try list.save(at: Double(n) / 3, label: "Time") }
    let old = list.entries[1]
    try list.save(at: 1.0 / 3, label: "المشهد")
    #expect(list.entries.count == 64 && list.entries[1].label == "المشهد")
    let removedStale = list.remove(old)
    #expect(!removedStale)
    let snapshot = list.entries
    for invalid in [Double.nan, .infinity, -1, 25, 90] {
      #expect(throws: XVPError.seekUnavailable) { try list.save(at: invalid, label: "Other") }
    }
    for label in ["two\nlines", "a\0b", String(repeating: "α", count: 129)] {
      #expect(throws: XVPError.seekUnavailable) { try list.save(at: 0, label: label) }
    }
    #expect(list.entries == snapshot)
    let bytes = try list.archive(resumingAt: 90)
    let restored = try XVPBookmarks(mediaID: edition, duration: 90, restoring: bytes)
    #expect(restored.entries == snapshot && restored.resumePosition == 0)
    let removed = list.remove(snapshot[1])
    let repeated = list.remove(snapshot[1])
    #expect(removed && !repeated)
    #expect(throws: XVPError.seekUnavailable) { try list.archive(resumingAt: .nan) }
    #expect(throws: XVPError.seekUnavailable) {
      try XVPBookmarks(mediaID: UUID(), duration: 90, restoring: bytes)
    }
    #expect(throws: XVPError.seekUnavailable) {
      try XVPBookmarks(mediaID: edition, duration: 91, restoring: bytes)
    }
    for bad in [Data(), Data(bytes.dropLast()), Data(count: 65537)] {
      #expect(throws: XVPError.seekUnavailable) {
        try XVPBookmarks(mediaID: edition, duration: 90, restoring: bad)
      }
    }
  }

  @Test func markerBounds() throws {
    typealias Marker = XVPSkipMarkers.Marker
    let opening = Marker(.intro, start: 0, end: 2)
    let closing = Marker(.credits, start: 2, end: 4)
    let valid = try XVPSkipMarkers([opening, closing], duration: 4)
    #expect(valid.active(at: 0) == opening)
    #expect(valid.active(at: 2) == closing)
    for position in [Double.nan, .infinity, -1, 4, 10] {
      #expect(valid.active(at: position) == nil)
    }
    let many = (0..<33).map { Marker(.intro, start: Double($0), end: Double($0 + 1)) }
    #expect(throws: XVPError.seekUnavailable) { try XVPSkipMarkers(many, duration: 40) }
    for bad in [
      [opening, opening], [closing, opening], [.init(.credits, start: 2, end: 5)],
      [.init(.intro, start: -1, end: 1)], [.init(.intro, start: 0, end: .nan)],
    ] {
      #expect(throws: XVPError.seekUnavailable) { try XVPSkipMarkers(bad, duration: 4) }
    }
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func resumeAndSkip(_ path: XVPPlayer.Decoding) async throws {
    let url = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let file = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: file) }
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    let edition = UUID()
    try await player.open(url, decoding: path)
    let duration = try #require(player.duration)
    var list = try XVPBookmarks(mediaID: edition, duration: duration)
    let markers = try XVPSkipMarkers(
      [.init(.intro, start: 0, end: 1.5), .init(.credits, start: 3, end: 3.75)],
      duration: duration)
    let intro = try #require(markers.active(at: player.currentTime))
    try await player.seek(to: intro.end)
    try list.save(at: player.currentTime, label: "After introduction")
    try await player.seek(to: 3.25)
    try list.archive(resumingAt: player.currentTime).write(to: file, options: .atomic)
    try await player.shutdown()
    try await player.open(url, decoding: path)
    let restored = try XVPBookmarks(
      mediaID: edition, duration: try #require(player.duration), restoring: Data(contentsOf: file))
    try await player.seek(to: restored.resumePosition)
    #expect(abs(player.currentTime - 3.25) < 0.001 && player.state == .paused)
    let credits = try #require(markers.active(at: player.currentTime))
    #expect(credits.kind == .credits)
    try await player.seek(to: credits.end)
    #expect(abs(player.currentTime - 3.75) < 0.001)
    let entry = try #require(restored.entries.first)
    try await player.seek(to: entry.position)
    #expect(abs(player.currentTime - 1.5) < 0.001 && player.state == .paused)
  }
}
