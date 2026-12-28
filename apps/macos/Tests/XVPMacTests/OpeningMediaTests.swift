import Foundation
import Testing

@testable import MacUI

struct OpeningMediaTests {
  @Test func temporaryLocationsNeverPersist() {
    let source = URL(string: "https://example.org/a.m3u8?token=sample")!
    let store = History(file: .temporaryDirectory.appending(path: UUID().uuidString))
    store.open(source, title: "Test")
    #expect(store.entries.isEmpty)
  }

  @Test func localFilesAreEligible() {
    let store = History(file: .temporaryDirectory.appending(path: UUID().uuidString))
    store.open(URL(filePath: "/test.mov"), title: "Test")
    #expect(store.entries.count == 1)
  }

  @Test func detectsDropIntent() {
    let video = URL(filePath: "/media/file.mp4")
    let captions = URL(filePath: "/media/subtitles.SRT")
    let pictures = URL(filePath: "/media/file.ar.SUP")
    #expect(DropKind.intent([pictures]) == .captions)
    #expect(DropKind.intent([pictures, video]) == .pair)
    #expect(DropKind.intent([video]) == .media)
    #expect(DropKind.intent([captions]) == .captions)
    #expect(DropKind.intent([captions, video]) == .pair)
  }

  @Test func unsupportedDropDoesNotReplaceMovie() {
    #expect(DropKind.intent([.temporaryDirectory.appending(path: "example.pdf")]) == .unsupported)
    #expect(
      DropKind.intent([
        .temporaryDirectory.appending(path: "example.mov"),
        .temporaryDirectory.appending(path: "example.app"),
      ])
        == .unsupported)
  }

  @Test func opensWithCaptionsPrivately() async throws {
    let base = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let store = History(file: folder.appending(path: "history.json"))
    let session = Session(history: store, isPrivate: true)
    defer { session.close() }
    let caption = folder.appending(path: "test.srt")
    try "1\n00:00:00,000 --> 00:00:01,000\nOpening line.\n\n".write(
      to: caption, atomically: true, encoding: .utf8)
    session.open([caption, base])
    for _ in 0..<120 where session.player.searchableCues.isEmpty {
      try await Task.sleep(for: .milliseconds(50))
    }
    #expect(session.player.searchableCues.first?.text == "Opening line.")
    #expect(session.url == base)
    let matches = await CueSearch.search("oPeN", session.player.searchableCues)
    #expect(matches == [0])
    let misses = await CueSearch.search("absent", session.player.searchableCues)
    #expect(misses.isEmpty)
    session.savePlace()
    #expect(store.entries.isEmpty)
    #expect(!FileManager.default.fileExists(atPath: folder.appending(path: "history.json").path))
  }

  @Test func droppingSubtitlesAgainKeepsTheMovieAndTrack() async throws {
    let film = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let file = URL.temporaryDirectory.appending(path: UUID().uuidString + ".sup")
    defer { try? FileManager.default.removeItem(at: file) }
    try discSubtitles().write(to: file)
    let session = Session(
      history: History(file: file.appendingPathExtension("json")), isPrivate: true)
    defer { session.close() }
    session.open([film, file])
    for _ in 0..<120 where session.player.selectedSubtitleTrack?.codec != "hdmv_pgs_subtitle" {
      try await Task.sleep(for: .milliseconds(50))
    }
    let track = try #require(session.player.selectedSubtitleTrack)
    #expect(track.codec == "hdmv_pgs_subtitle")
    session.player.selectedSubtitleTrack = nil
    await session.addSubtitles([file], selects: true)
    #expect(session.player.selectedSubtitleTrack == track)
    #expect(session.url == film)
    #expect(session.player.subtitleTracks.filter { $0.codec == track.codec }.count == 1)
  }

  @Test func locateDoesNotLoseProgress() {
    let file = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: file) }
    let history = History(file: file)
    let old = URL(filePath: "/old.mp4")
    let new = URL(filePath: "/new.mp4")
    history.open(old, title: "old")
    history.keep(old, position: 72, duration: 300)
    history.remember(Data([1]), of: old)
    let entry = history.entries[0]
    history.open(new, title: "new")
    history.keep(new, position: 104, duration: 300)
    history.move(entry, to: new)
    #expect(history.entries.count == 1)
    #expect(history[new]?.position == 104)
    #expect(history[new]?.bookmark == nil)
    history.move(entry, to: new)
    #expect(history.entries.count == 1)
  }

  @Test func historyLaunchOverrideWinsWithoutChangingSavedSettings() throws {
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    store.set("NO", forKey: "history")
    store.set("NO", forKey: "posters")
    let preferences = Preferences(store: store)
    #expect(!preferences.remembersHistory && !preferences.showsPosters)
    #expect(store.string(forKey: "history") == "NO")
  }
}

/// A white rectangle in the lower half of a 128 by 72 picture.
func discSubtitles() -> Data {
  var data = Data()
  func segment(_ kind: UInt8, _ body: [UInt8]) {
    data += [80, 71, 0, 0, 0, 0, 0, 0, 0, 0, kind, 0, UInt8(body.count)] + body
  }
  segment(22, [0, 128, 0, 72, 16, 0, 0, 128, 0, 0, 1, 0, 0, 0, 0, 0, 48, 0, 55])
  segment(20, [0, 0, 1, 235, 128, 128, 255])
  let row: [UInt8] = [0, 160, 1, 0, 0]
  segment(
    21, [0, 0, 0, 192, 0, 0, 34, 0, 32, 0, 6] + Array(repeating: row, count: 6).flatMap { $0 })
  segment(128, [])
  return data
}
