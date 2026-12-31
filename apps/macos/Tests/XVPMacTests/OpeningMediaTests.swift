import AVFoundation
import SwiftUI
import Testing

@testable import MacUI

struct OpeningMediaTests {
  @Test(arguments: ["Shows", "Shows.srt", "Shows.m3u", "Shows.xvpsession"])
  func droppingAFolderUsesItsContentsEvenWithAFileExtension(_ name: String) async throws {
    let files = FileManager.default
    let base = URL.temporaryDirectory.appending(path: UUID().uuidString)
    let folder = base.appending(path: name)
    try files.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? files.removeItem(at: base) }
    for path in ["Season 10", "Season 2", "Season 2/Extras", ".ignored"] {
      try files.createDirectory(at: folder.appending(path: path), withIntermediateDirectories: true)
    }
    let playable = [
      "2.mp4", "10.mp4", "Season 2/Track.m4a", "Season 2/Extras/Film.mkv", "Season 10/Trailer.mov",
    ]
    for path in playable + [".other.mov", "notes.txt", "2.en.srt", ".ignored/Film.mov"] {
      try Data().write(to: folder.appending(path: path))
    }
    try files.createSymbolicLink(
      at: folder.appending(path: "Season 2/Back"), withDestinationURL: folder)
    #expect(DropKind.intent([folder]) == .media)
    #expect(!SavedPlayback.recognizes(folder))
    let found = await MediaFiles.media(in: [folder])
    #expect(
      found.map(\.url.standardizedFileURL.path)
        == playable.map { folder.appending(path: $0).standardizedFileURL.path })
  }

  @Test func openingAFilmTwiceAtOnceMakesOneWindow() async throws {
    _ = NSApplication.shared
    let file = URL(filePath: #filePath).appending(path: "../../../../../testdata/Clip.mp4")
      .standardizedFileURL
    let windows = Windows()
    for _ in 0..<3 { windows.open([file], privately: true) }
    defer { for player in windows.players { player.discard() } }
    #expect(windows.players.count == 1)
    let session = try #require(windows.front)
    session.player.isMuted = true
    try await until("opens") { session.url == file }
    windows.open([file], privately: true)
    #expect(windows.players.count == 1)
    windows.open([file.deletingLastPathComponent().appending(path: "Still.mp4")], privately: true)
    #expect(windows.players.count == 2)
  }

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

  @Test(arguments: ["Bilingual.mkv", "Bilingual.mp4"])
  func togglingSubtitlesRestoresBothLanguages(file: String) async throws {
    let film = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/\(file)").standardizedFileURL
    let session = Session(isPrivate: true)
    defer { session.close() }
    let player = session.player
    player.isMuted = true
    try await player.open(film)
    let tracks = player.subtitleTracks
    try #require(tracks.count == 2)
    session.choose(subtitles: tracks[0])
    player.secondarySubtitleTrack = tracks[1]
    try #require(player.secondarySubtitleTrack == tracks[1])
    session.toggleSubtitles()
    #expect(player.selectedSubtitleTrack == nil && player.secondarySubtitleTrack == nil)
    session.toggleSubtitles()
    #expect(player.selectedSubtitleTrack == tracks[0])
    #expect(player.secondarySubtitleTrack == tracks[1])
    try await player.seek(to: 3.5)
    for _ in 0..<120 where player.secondaryCues.first?.text != "Zwei" {
      try await Task.sleep(for: .milliseconds(50))
    }
    #expect(session.subtitleText == "Two")
    #expect(player.secondaryCues.first?.text == "Zwei")
  }

  @Test func trackNamesLocalizeLanguageCodesAndKeepCustomTitles() async throws {
    let session = Session(isPrivate: true)
    defer { session.close() }
    let player = session.player
    let data = Data("1\n00:00:00,000 --> 00:00:03,000\nOne\n".utf8)
    for (label, language) in [("dan", "da"), ("ara", "ar"), ("nor", "nb")] {
      let track = try await player.addSubtitles(data, label: label, language: language)
      let name = try #require(Locale.current.localizedString(forIdentifier: language))
      #expect(track.title(in: player.subtitleTracks) == name)
    }
    for label in ["SDH", "Danish commentary", "fin"] {
      let track = try await player.addSubtitles(data, label: label, language: "da")
      #expect(track.title(in: player.subtitleTracks) == label)
    }
  }

  @Test func twoSubtitlesWithTheSameNameHaveDistinctMenuTitles() async throws {
    let film = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Bilingual.mkv").standardizedFileURL
    let session = Session(isPrivate: true)
    defer { session.close() }
    let player = session.player
    try await player.open(film)
    let tracks = player.subtitleTracks
    try #require(tracks.count == 2)
    let english = tracks[0].title(in: tracks)
    let german = tracks[1].title(in: tracks)
    let file = try await player.addSubtitles(
      Data("1\n00:00:00,000 --> 00:00:03,000\nOne\n".utf8), label: english, language: "en")
    let choices = player.subtitleTracks
    #expect(file.title(in: choices) != tracks[0].title(in: choices))
    #expect(tracks[1].title(in: choices) == german)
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

  @Test @MainActor func theNextFilmIsOfferedNearTheEnd() async throws {
    let clip = AVURLAsset(
      url: URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL)
    let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    // A short film offers nothing.
    let long = AVMutableComposition()
    let whole = CMTimeRange(start: .zero, duration: try await clip.load(.duration))
    while long.duration.seconds < 30 {
      try await long.insertTimeRange(whole, of: clip, at: long.duration)
    }
    let films = ["one.mov", "two.mov"].map { folder.appending(path: $0) }
    let export = try #require(
      AVAssetExportSession(asset: long, presetName: AVAssetExportPresetPassthrough))
    try await export.export(to: films[0], as: .mov)
    try FileManager.default.copyItem(at: films[0], to: films[1])
    let suite = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: suite))
    defer { store.removePersistentDomain(forName: suite) }
    let session = Session(
      preferences: Preferences(store: store),
      history: History(file: folder.appending(path: "history.json")))
    defer { session.close() }
    session.player.isMuted = true
    session.open(films)
    for _ in 0..<120 where !session.canSeek { try await Task.sleep(for: .milliseconds(50)) }
    let card = NSHostingView(rootView: UpNext(session: session))
    let length = try #require(session.player.duration)
    session.seek(to: length - 10, quietly: true)
    session.player.play()
    try await Task.sleep(for: .seconds(1))
    let hidden = card.fittingSize.height
    for _ in 0..<80 where card.fittingSize.height <= hidden {
      try await Task.sleep(for: .milliseconds(50))
    }
    #expect(card.fittingSize.height > hidden)
    #expect(session.queue.currentIndex == 0)

    session.chrome.hold(.keyboard, true)
    let canvas = NSHostingView(
      rootView: PlayerScreen(session: session).environment(\.accessibilityEnabled, true))
    canvas.sizingOptions = []
    let panel = NSPanel(
      contentRect: CGRect(origin: .zero, size: WindowGeometry.least),
      styleMask: [.titled, .nonactivatingPanel, .fullSizeContentView], backing: .buffered,
      defer: false)
    panel.isReleasedWhenClosed = false
    panel.contentView = canvas
    defer { panel.close() }
    for y in [0.0, 0.5, 1.0] {
      session.preferences.controllerPlace = CGPoint(x: 0.5, y: y)
      session.showsStatistics = true
      try await Task.sleep(for: .milliseconds(200))
      canvas.layoutSubtreeIfNeeded()
      let elements = (canvas.accessibilityChildren() ?? []).map { $0 as AnyObject }
      let controls = try #require(
        elements.first {
          $0.accessibilityLabel?() == String(localized: .macControls)
        }?.accessibilityFrame?())
      for label in [String(localized: .macPlayNext), String(localized: .macStopAfterThisVideo)] {
        let button = try #require(
          elements.first { $0.accessibilityLabel?() == label }?.accessibilityFrame?())
        #expect(panel.frame.contains(button))
        #expect(!controls.intersects(button))
      }
    }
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

  @Test func chapterPicturesSurviveThePanelButNotTheMovie() async throws {
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let settings = Preferences(store: store)
    settings.showsPosters = true
    settings.hidesSpoilers = false
    let session = Session(preferences: settings, isPrivate: true)
    defer { session.close() }
    session.player.isMuted = true
    let film = URL(filePath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../samples/night-signal.mp4").standardizedFileURL
    session.queue.items = [.init(film), .init(film)]
    try await session.queue.play(session.queue.items[0].id)
    session.player.pause()
    session.panel = .chapters
    let picture = try #require(session.chapterPicture(at: 12))
    let leaving = Task { await picture.load() }
    leaving.cancel()
    await leaving.value
    #expect(picture.image == nil)
    await picture.load()
    let image = try #require(picture.image)
    session.panel = nil
    session.panel = .chapters
    #expect(session.chapterPicture(at: 12)?.image === image)
    #expect(session.chapterPicture(at: 24)?.image == nil)
    #expect(session.player.currentTime < 12)
    settings.hidesSpoilers = true
    #expect(session.chapterPicture(at: 12) == nil)
    settings.hidesSpoilers = false
    settings.showsPosters = false
    #expect(session.chapterPicture(at: 12) == nil)
    settings.showsPosters = true
    try await session.queue.play(session.queue.items[1].id)
    let next = try #require(session.chapterPicture(at: 12))
    #expect(next.image == nil)
    #expect(next !== picture)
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
    history.rememberDelay(0.4, for: "en", in: old)
    history.open(new, title: "new")
    history.keep(new, position: 104, duration: 300)
    history.rememberDelay(-1, for: "en", in: new)
    history.rememberDelay(2, for: "ar", in: new)
    history.move(entry, to: new)
    #expect(history.entries.count == 1)
    #expect(history[new]?.position == 104)
    #expect(history[new]?.bookmark == nil)
    #expect(history[new]?.delays == ["en": 0.4, "ar": 2])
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
