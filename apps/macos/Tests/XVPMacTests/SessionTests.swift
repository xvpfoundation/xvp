import Foundation
import Network
import Testing

@testable import MacUI

struct SessionTests {
  @Test func theReadoutAloneDoesNotRecordNetworkGraphs() async throws {
    let clip = URL(filePath: #filePath).appending(path: "../../../../../testdata/Clip.mp4")
    let server = try await Server(try Data(contentsOf: clip.standardizedFileURL))
    let url = try #require(URL(string: "http://127.0.0.1:\(server.port)/a.mp4"))
    let session = Session(isPrivate: true)
    defer { session.close() }
    session.player.isMuted = true
    session.open([url])
    for _ in 0..<120 where !session.isPlaying {
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(session.url == url && session.isPlaying)
    session.player.pause()
    let monitor = session.monitor
    monitor.show(session)
    defer { monitor.hide() }
    for _ in 0..<100 where monitor.numbers == nil {
      try await Task.sleep(for: .milliseconds(20))
    }
    try #require(monitor.numbers != nil)
    #expect(monitor.history.samples.isEmpty)

    for _ in 0..<20 {
      monitor.show(session, graphs: true)
      monitor.hide(graphs: true)
    }
    monitor.show(session, graphs: true)
    for _ in 0..<120 where monitor.history.samples.isEmpty {
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(!monitor.history.samples.isEmpty)
    monitor.hide(graphs: true)
    #expect(monitor.history.samples.isEmpty)
    #expect(monitor.numbers != nil)
    try await Task.sleep(for: .milliseconds(1200))
    #expect(monitor.history.samples.isEmpty)
  }

  /// Gives the same film for every address. One from a file would be in the list of the last
  /// documents of this Mac.
  private final class Server {
    private let listener: NWListener
    let port: UInt16

    init(_ film: Data) async throws {
      let listener = try NWListener(using: .tcp)
      let head = "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: \(film.count)\r\n"
      let answer = Data("\(head)Connection: close\r\n\r\n".utf8) + film
      listener.newConnectionHandler = { connection in
        connection.start(queue: .global())
        connection.receive(minimumIncompleteLength: 1, maximumLength: 65_536) { _, _, _, _ in
          connection.send(content: answer, isComplete: true, completion: .contentProcessed { _ in })
        }
      }
      let states = AsyncStream<NWListener.State> { states in
        listener.stateUpdateHandler = { states.yield($0) }
      }
      listener.start(queue: .global())
      for await state in states where state != .setup { break }
      self.listener = listener
      port = try #require(listener.port).rawValue
    }

    isolated deinit { listener.cancel() }
  }

  /// The status does not change between them, and the session has to notice all the same.
  @Test func eachFilmOfAPlaylistIsRememberedWithoutAGapBetweenThem() async throws {
    let clip = URL(filePath: #filePath).appending(path: "../../../../../testdata/Clip.mp4")
    let server = try await Server(try Data(contentsOf: clip.standardizedFileURL))
    let folder = URL.temporaryDirectory.appending(path: "session-\(UUID())")
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    let name = "session-\(UUID())"
    defer {
      try? FileManager.default.removeItem(at: folder)
      UserDefaults().removePersistentDomain(forName: name)
    }
    let history = History(file: folder.appending(path: "history.json"))
    let store = try #require(UserDefaults(suiteName: name))
    let session = Session(preferences: Preferences(store: store), history: history)
    defer { session.close() }
    session.player.isMuted = true
    let films = try ["a", "b"].map {
      try #require(URL(string: "http://127.0.0.1:\(server.port)/\($0).mp4"))
    }
    session.open(films)
    let deadline = ContinuousClock.now + .seconds(20)
    while history.entries.count < 2, ContinuousClock.now < deadline {
      try await Task.sleep(for: .milliseconds(20))
    }
    #expect(history.entries.map(\.url) == films.reversed())
    #expect(session.queue.currentIndex == 1 && session.player.status == .playing)
  }

  private func play(_ files: [String], _ work: (Session) async throws -> Void) async throws {
    let root = URL(filePath: #filePath).appending(path: "../../../../..").standardizedFileURL
    let name = "session-\(UUID())"
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let session = Session(preferences: Preferences(store: store), isPrivate: true)
    defer { session.close() }
    session.player.isMuted = true
    session.open(files.map { root.appending(path: $0) })
    try await until("plays") { session.isPlaying && session.player.currentTime > 0.05 }
    try #require(session.queue.items.count == files.count && session.queue.currentIndex == 0)
    try await work(session)
  }

  @Test func aSkipKeepsTheWayBackFromAJump() async throws {
    try await play(["samples/night-signal.mp4"]) { session in
      session.player.pause()
      session.seek(to: 40, quietly: true)
      session.seek(to: 5, quietly: true)
      for forward in [true, true, false] { session.skip(forward: forward, by: 5, quietly: true) }
      #expect(session.player.currentTime == 10)
      session.goBack()
      #expect(session.player.currentTime == 40 && !session.canGoBack)
    }
  }

  @Test func replayingAfterSleepRestoresAutomaticAdvance() async throws {
    try await play(["testdata/Clip.mp4", "samples/night-signal.mp4"]) { session in
      session.setSleep(.item)
      session.seek(to: 3.5, quietly: true)
      try await until("ends") { session.player.status == .ended && session.sleep == nil }
      #expect(session.sleep == nil && session.queue.currentIndex == 0)
      session.togglePlayback()
      try await until("starts over") { session.player.status == .playing }
      session.seek(to: 3.5, quietly: true)
      try await until("goes on") { session.queue.currentIndex == 1 }
    }
  }

  @Test func lastChapterTimerStopsBeforeTheNextItem() async throws {
    try await play(["testdata/Clip.mp4", "samples/night-signal.mp4"]) { session in
      let end = try #require(session.player.duration) - 0.05
      for _ in 0..<6 {
        session.seek(to: end - 0.4, quietly: true)
        session.setSleep(.chapter(end))
        try await until("stops") { session.sleep == nil }
        try await Task.sleep(for: .milliseconds(300))
        try #require(session.queue.currentIndex == 0 && !session.isPlaying)
        session.togglePlayback()
        try await until("starts over") { session.player.status == .playing }
      }
    }
  }

  @Test func seekingPastTheTimerMovesItToTheNewChapterEnd() async throws {
    try await play(["samples/night-signal.mp4"]) { session in
      let chapters = session.chapters
      try #require(chapters.count == 5)
      session.setSleep(.chapter(chapters[0].end))
      session.goToChapter(forward: true)
      #expect(session.sleep == .chapter(chapters[1].end))
      try await until("arrives") { session.player.clock.time > chapters[1].start + 0.2 }
      #expect(session.isPlaying && session.sleep == .chapter(chapters[1].end))
      session.seek(to: 3, quietly: true)
      try await until("goes back") { session.player.clock.time < 4 }
      #expect(session.sleep == .chapter(chapters[1].end))
      session.scrubbing.move(to: chapters[2].start + 1)
      session.scrubbing.end()
      try await until("plays again") { session.player.clock.time > chapters[2].start + 1.2 }
      #expect(session.isPlaying && session.sleep == .chapter(chapters[2].end))
      session.seek(to: chapters[2].end - 0.4, quietly: true)
      try await until("stops") { session.sleep == nil }
      #expect(!session.isPlaying && abs(session.player.currentTime - chapters[2].end) < 0.5)
    }
  }

  @Test func aQuickSkipAndUndoKeepTheLaterChapterTimer() async throws {
    try await play(["samples/night-signal.mp4"]) { session in
      session.player.pause()
      session.seek(to: 1, quietly: true)
      session.setSleep(.chapter(12))
      session.skip(forward: true, by: 25, quietly: true)
      session.goBack()
      #expect(session.sleep == .chapter(36))
      try await until("settles") { session.player.seekTarget == nil }
      #expect(session.sleep == .chapter(36))
    }
  }
}

func until(_ what: Comment, _ isTrue: () -> Bool) async throws {
  let deadline = ContinuousClock.now + .seconds(8)
  while !isTrue(), ContinuousClock.now < deadline { try await Task.sleep(for: .milliseconds(20)) }
  try #require(isTrue(), what)
}
