import AppKit
import Testing
import XVP

@testable import MacUI

struct PlaybackLibraryTests {
  @Test func recordingShortcutsRespectsReservedKeysAndSurvivesRelaunch() throws {
    var keys = KeyBindings()
    for letter in KeyBindings.choices {
      for modifiers: NSEvent.ModifierFlags in [[], .option, .control, [.shift, .option]] {
        if let key = KeyBindings.shortcut(letter, modifiers: modifiers),
          keys.assign(key, to: .nextChapter)
        {
          #expect(keys.action(letter, modifiers: modifiers) == .chapter(forward: true))
          #expect(!keys.available(key, for: .loop))
        }
      }
    }
    #expect(KeyBindings.shortcut("c", modifiers: .command) == nil)
    #expect(KeyBindings.shortcut("a", modifiers: [.control, .option]) == nil)
    #expect(KeyBindings.shortcut(" ", modifiers: []) == nil)
    keys.assign("⌥s", to: .slower)
    let restored = try JSONDecoder().decode(KeyBindings.self, from: JSONEncoder().encode(keys))
    #expect(restored.action("[", modifiers: []) == nil)
    #expect(restored.action("s", modifiers: .option) == .slower)
    #expect(restored.action(" ", modifiers: []) == .togglePlayback)
  }

  @Test func restoringAShortcutKeepsReservedKeysWithTheirCommand() throws {
    for command in KeyBindings.Command.allCases {
      var keys = KeyBindings()
      keys.assign("u", to: command)
      try #require(keys[command] == "u")
      let input: (String, NSEvent.ModifierFlags) =
        switch command {
        case .nextChapter: (KeyAction.right, [.command, .shift])
        case .previousChapter: (KeyAction.left, [.command, .shift])
        case .loop: ("l", [.command, .shift])
        default: (command.rawValue, [])
        }
      let key = try #require(KeyBindings.shortcut(input.0, modifiers: input.1))
      if !KeyBindings.choices.contains(key) { #expect(!keys.available(key, for: .play)) }
      keys.assign(key, to: command)
      #expect(keys == KeyBindings())
    }
  }

  @Test func equalizerPresetsSurviveReopeningSettings() throws {
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let settings = Preferences(store: store)
    let bands: [Int8] = [-12, 0, 3, 5, 6, 3, 4, 2, 1, 12]
    for i in 0..<50 {
      settings.saveEqualizer("Pair \(i)", gains: bands)
    }
    settings.saveEqualizer("  ", gains: bands)
    settings.saveEqualizer("pair 1", gains: [Int8](repeating: 0, count: 10))
    settings.saveEqualizer("Bad", gains: [14])
    settings.saveEqualizer("Kitchen", gains: bands, replacing: "Pair 0")
    let next = Preferences(store: store)
    #expect(next.equalizers.count == 50)
    #expect(next.equalizers["Kitchen"] == bands)
    #expect(next.equalizers["Pair 1"] == bands)
    next.equalizers["Kitchen"] = nil
    #expect(Preferences(store: store).equalizers.count == 49)
  }

  @Test func subtitleTimingBelongsToTheFilmAndTrack() throws {
    let path = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: path) }
    let history = History(file: path)
    let film = URL(filePath: "/A/Film.mp4")
    let other = URL(filePath: "/B/Film.mp4")
    history.open(film, title: "Movie")
    history.open(other, title: "Movie")
    for n in 1...100 {
      history.rememberDelay(Double(n) / 10, for: "en", in: film)
      history.rememberDelay(-Double(n) / 10, for: "ar", in: film)
    }
    history.write()
    let saved = History(file: path)
    #expect(saved[film]?.delays == ["en": 10, "ar": -10])
    #expect(saved[other]?.delays == nil)
    saved.rememberDelay(0, for: "ar", in: film)
    #expect(saved[film]?.delays == ["en": 10])
    saved.rememberDelay(0, for: "en", in: film)
    #expect(saved[film]?.delays == nil)
  }

  @Test func recentTimeAndPreviewsUseOnlyPlayablePositions() {
    var entry = History.Entry(url: URL(filePath: "/Film.mkv"), title: "Movie", date: .now)
    #expect(entry.remaining == nil)
    #expect(entry.preview(at: 0.5) == nil)
    entry.position = 118.2
    entry.duration = 119
    #expect(entry.remaining == 1)
    for i in -100...1000 {
      let time = entry.preview(at: Double(i) / 100)
      #expect((time ?? -1) >= 0 && (time ?? 120) < entry.duration)
    }
    entry.position = 119
    #expect(entry.remaining == nil)
    entry.url = URL(string: "https://example.org/film.mp4")!
    #expect(entry.preview(at: 0.1) == nil)
    entry.url = URL(filePath: "/Music.mp3")
    #expect(entry.preview(at: 0.1) == nil)
  }

  @Test func scrollingPastPicturesCancelsWork() async throws {
    let clip = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let requests = (0..<80).map { i in
      Task { await PreviewFrame(url: clip, time: Double(i % 10) / 10).image() }
    }
    for task in requests.dropLast() { task.cancel() }
    for task in requests.dropLast() { #expect(await task.value == nil) }
    let final = await requests.last?.value
    #expect(final != nil)
  }

  @Test func bookmarksFollowTheirMovieAndRespectPrivacy() throws {
    let path = URL.temporaryDirectory.appending(path: UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: path) }
    let history = History(file: path)
    let file = URL(filePath: "/example.mov")
    history.open(file, title: "Movie")
    history.addMarker(" Scene ", at: 3, to: file)
    history.addMarker("  ", at: 4, to: file)
    history.write()
    let saved = History(file: path)
    #expect(saved[file]?.markers?.map(\.name) == ["Scene"])
    let session = Session(history: saved, isPrivate: true)
    #expect(session.markers.isEmpty && !session.canSaveSession)
    session.close()
    let marker = try #require(saved[file]?.markers?.first)
    saved.removeMarker(marker, from: file)
    #expect(saved[file]?.markers?.isEmpty == true)
  }

  @Test func sessionRestoresExactItemAndTime() throws {
    let files = [URL(filePath: "/Clip A.mov"), URL(filePath: "/Film.mkv")]
    let snapshot = try #require(SavedPlayback(files: files, index: 1, position: 72.45))
    let copy = try SavedPlayback.decode(JSONEncoder().encode(snapshot))
    #expect(copy == snapshot)
    #expect(SavedPlayback(files: files, index: 2, position: 0) == nil)
    #expect(SavedPlayback(files: files, index: 0, position: -.infinity) == nil)
    #expect(
      SavedPlayback(
        files: [URL(string: "https://example.com/v.mp4?token=abcd")!], index: 0, position: 0) == nil
    )
  }

  @Test func keyReassignmentAvoidsConflicts() {
    var map = KeyBindings()
    let first = map.assign("r", to: .mute)
    let conflict = map.assign("r", to: .captions)
    #expect(first && !conflict)
    #expect(map.action("r", modifiers: []) == .toggleMute)
    #expect(map.action("m", modifiers: []) == nil)
    #expect(map.action("r", modifiers: [.command]) == nil)
    #expect(map.action(" ", modifiers: []) == .togglePlayback)
  }

  @Test func dialogueRangeIsClipped() async throws {
    let data = Data("1\n00:00:01,000 --> 00:00:04,000\nHello\n\n".utf8)
    let cue = try #require(try await XVPCue.parse(data).first)
    #expect(Dialogue.range(cue, delay: -2, in: 0...5) == 0...2)
    #expect(Dialogue.range(cue, delay: 1, in: 0...4) == 2...4)
    #expect(Dialogue.range(cue, delay: 9, in: 0...5) == nil)
  }

  @Test func subtitleDownloadIsAnExplicitSecureLink() {
    #expect(CaptionDownload.url("https://example.org/captions.vtt") != nil)
    #expect(CaptionDownload.url("https://user:pass@example.org/clip.srt") == nil)
    #expect(CaptionDownload.url("file:///private/notes.srt") == nil)
    #expect(CaptionDownload.url("http://example.org/test.srt") == nil)
    // Pictures take far more room than text.
    let limits = ["disc.SUP", "words.srt"].map { CaptionDownload.limit(for: URL(filePath: $0)) }
    #expect(limits == [32 << 20, 2 << 20])
  }

  @Test func sessionDocumentAndPlaylistRoundTrip() async throws {
    let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let files = ["One film.mov", "الثاني.mp4"].map { folder.appending(path: $0) }
    for file in files { try FileManager.default.copyItem(at: source, to: file) }
    let saved = try #require(SavedPlayback(files: files, index: 1, position: 1.5))
    let document = folder.appending(path: "films.xvpsession")
    try await saved.write(to: document, playlist: false)
    let session = Session(isPrivate: true)
    session.player.isMuted = true
    defer { session.close() }
    session.open([document])
    for _ in 0..<120 where !session.canSeek { try await Task.sleep(for: .milliseconds(50)) }
    try #require(session.canSeek)
    session.player.pause()
    #expect(session.queue.currentIndex == 1)
    #expect(session.url == files[1])
    #expect(session.queue.currentItem?.options.start == 1.5)
    let playlist = folder.appending(path: "films.m3u")
    try await saved.write(to: playlist, playlist: true)
    let loaded = try await XVPQueue.playlist(playlist)
    #expect(loaded.map(\.url).map(\.path) == files.map(\.path))
  }

  @Test func bilingualReplayAndLoop() async throws {
    let film = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let session = Session(isPrivate: true)
    defer { session.close() }
    session.player.isMuted = true
    session.open([film])
    for _ in 0..<120 where !session.canSeek { try await Task.sleep(for: .milliseconds(50)) }
    try #require(session.canSeek)
    let first = try await session.player.addSubtitles(
      Data("1\n00:00:00,000 --> 00:00:02,000\nHello\n\n".utf8), label: "First")
    let next = try await session.player.addSubtitles(
      Data("1\n00:00:00,000 --> 00:00:02,000\nمرحبا\n\n".utf8), label: "Second")
    session.choose(subtitles: first, quietly: true)
    session.player.secondarySubtitleTrack = next
    let line = try #require(session.lines.first)
    session.playLine(line, repeating: true)
    try await Task.sleep(for: .milliseconds(180))
    #expect(session.player.repeatedSection == 0...2)
    #expect(session.player.cues.first?.text == "Hello")
    #expect(session.player.secondaryCues.first?.text == "مرحبا")
    session.playLine(line, repeating: false)
    #expect(session.player.repeatedSection == nil)
    session.choose(subtitles: nil, quietly: true)
    #expect(session.player.secondaryCues.isEmpty)
  }

  @Test func removingAnotherTrackIsUndoableAfterAdvancing() async throws {
    let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let session = Session(isPrivate: true)
    defer { session.close() }
    session.player.isMuted = true
    session.open([source, source, source])
    for _ in 0..<120 where !session.canSeek { try await Task.sleep(for: .milliseconds(50)) }
    let ids = session.queue.items.map(\.id)
    try #require(ids.count == 3)
    let undo = UndoManager()
    undo.groupsByEvent = false
    undo.beginUndoGrouping()
    session.removeItems([ids[1]], undo: undo)
    undo.endUndoGrouping()
    #expect(session.queue.items.map(\.id) == [ids[0], ids[2]])
    try await session.queue.next()
    undo.undo()
    #expect(session.queue.items.map(\.id) == ids)
    #expect(session.queue.currentItem?.id == ids[2])
    undo.redo()
    #expect(session.queue.items.map(\.id) == [ids[0], ids[2]])
  }
}
