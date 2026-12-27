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
