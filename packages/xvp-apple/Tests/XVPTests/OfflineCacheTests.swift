#if os(macOS) || targetEnvironment(simulator)
  import Foundation
  import Testing

  @testable import XVP

  private let port = ProcessInfo.processInfo.environment["XVP_OFFLINE_PORT"].flatMap(UInt16.init)
  private func resource(_ route: String) throws -> URL {
    let value = try #require(port)
    return try #require(URL(string: "http://127.0.0.1:\(value)/\(route)"))
  }

  extension CodecTests {
    /// The bytes come in pieces of the network. One at a time costs twenty times the processor.
    @Test func aFileArrivesInPieces() async throws {
      let file = Data((0..<3_000_000).map { UInt8(truncatingIfNeeded: $0 / 251) })
      let server = try await MediaServer { request in
        switch request.path {
        case "/moved": .status(302, headers: ["Location": "/file"])
        case "/cut": MediaServer.Response(body: file, cut: 1_000_000)
        default: MediaServer.Response(body: file)
        }
      }
      let session = URLSession(configuration: .ephemeral)
      defer { session.invalidateAndCancel() }
      func load(_ path: String) async throws -> (status: Int?, pieces: [Data]) {
        let request = SingleFileRequest(
          URLRequest(url: server.url.appending(path: path)), in: session)
        let response = try await request.response() as? HTTPURLResponse
        var pieces: [Data] = []
        for try await piece in request.pieces { pieces.append(piece) }
        return (response?.statusCode, pieces)
      }
      let (status, pieces) = try await load("file")
      #expect(status == 200 && pieces.count < 3000)
      #expect(Data(pieces.joined()) == file)
      #expect(try await load("moved").status == 302)
      await #expect(throws: URLError.self) { try await load("cut") }

      let small = try XVPMediaSession(origin: server.url)
      await #expect(throws: XVPMediaSession.Failure.tooLarge) {
        try await small.source(for: server.url.appending(path: "file"), maxBytes: 2_999_999)
      }
      let source = try await small.source(
        for: server.url.appending(path: "file"), maxBytes: file.count)
      #expect(source.length == file.count)
    }

    @Test(.timeLimit(.minutes(1)))
    func aRequestThatEndsBeforeAnybodyWaitsStillAnswers() async throws {
      let session = URLSession(configuration: .ephemeral)
      defer { session.invalidateAndCancel() }
      let request = SingleFileRequest(
        URLRequest(url: try #require(URL(string: "http://127.0.0.1:9/"))), in: session)
      request.cancel()
      await #expect(throws: URLError.self) { for try await _ in request.pieces {} }
      // The end of the pieces came last, so the answer is there already.
      let error = await #expect(throws: URLError.self) { try await request.response() }
      #expect(error?.code == .cancelled)
    }

    @Test(.enabled(if: port != nil), arguments: [false, true])
    func offlineEviction(byBytes: Bool) async throws {
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let size = try Data(contentsOf: clip).count
      let name = UUID().uuidString.lowercased()
      func handle() throws -> XVPOfflineCache {
        try XVPOfflineCache(
          name: name, maxBytes: size * (byBytes ? 2 : 8), maxEntries: byBytes ? 8 : 2)
      }
      let cache = try handle()
      try await cache.download(resource("clip"), for: "first")
      try await cache.download(resource("chunked"), for: "second")
      let reopened = try handle()
      #expect(try await reopened.entries().map(\.bytes) == [size, size])
      let held = try #require(try await reopened.source(for: "second"))
      _ = try #require(try await reopened.source(for: "first"))
      let removed = try await cache.download(resource("clip"), for: "third")
      #expect(removed == ["second"])
      #expect(try await reopened.source(for: "second") == nil)
      #expect(try await reopened.entries().map(\.key) == ["third", "first"])
      let replaced = try await cache.download(resource("clip"), for: "first")
      #expect(replaced.isEmpty)
      try await cache.removeAll()
      #expect(try await reopened.entries().isEmpty)
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(held, autoplay: true)
      try await wait(player) { player.currentTime > 0.25 && player.progress.videoFrames > 2 }
      #expect(player.progress.audioBuffers > 0)
      player.pause()
      try await player.seek(to: 2)
      #expect(abs(player.currentTime - 2) < 0.1)
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: port != nil))
    func offlineRejection() async throws {
      #expect(throws: XVPOfflineCache.Failure.invalidIdentifier) {
        try XVPOfflineCache(name: "../test", maxBytes: 1)
      }
      let cache = try XVPOfflineCache(name: UUID().uuidString.lowercased(), maxBytes: 400_000)
      try await cache.download(resource("clip"), for: "first")
      let before = try await cache.entries()
      for route in ["redirect", "no-store", "partial", "login", "oversized", "missing"] {
        do {
          try await cache.download(resource(route), for: "first")
          Issue.record("Unexpectedly accepted \(route)")
        } catch {
          print("XVP OFFLINE rejected \(route) as \(type(of: error))")
        }
        #expect(try await cache.entries() == before)
      }
      let job = Task { try await cache.download(resource("delayed"), for: "first") }
      try await Task.sleep(for: .milliseconds(150))
      job.cancel()
      await #expect(throws: CancellationError.self) { try await job.value }
      #expect(try await cache.entries() == before)
      try await cache.remove("first")
      #expect(try await cache.entries().isEmpty)
    }

    @Test(.enabled(if: port != nil))
    func offlinePurgeAndCorruptIndex() async throws {
      let name = UUID().uuidString.lowercased()
      let root = URL.cachesDirectory.appending(path: "XVP/Offline/v1").appending(path: name)
      let cache = try XVPOfflineCache(name: name, maxBytes: 400_000)
      try await cache.download(resource("clip"), for: "kept")
      defer { try? FileManager.default.removeItem(at: root) }
      let index = root.appending(path: "index.json")
      let record = try Data(contentsOf: index)
      let files = try FileManager.default.contentsOfDirectory(atPath: root.path)
      let file = try #require(files.first { UUID(uuidString: $0) != nil })
      try Data("[] invalid".utf8).write(to: index, options: .atomic)
      await #expect(throws: XVPOfflineCache.Failure.corruptIndex) {
        try await cache.entries()
      }
      try record.write(to: index, options: .atomic)
      #expect(try await cache.source(for: "kept") != nil)
      try FileManager.default.removeItem(at: root.appending(path: file))
      #expect(try await cache.source(for: "kept") == nil)
      #expect(try await cache.entries().isEmpty)
    }

    @Test(.enabled(if: port != nil))
    func offlineRemovalDuringTransfer() async throws {
      let name = UUID().uuidString.lowercased()
      let cache = try XVPOfflineCache(name: name, maxBytes: 400_000)
      let second = try XVPOfflineCache(name: name, maxBytes: 400_000)
      let job = Task { try await cache.download(resource("delayed"), for: "old") }
      try await Task.sleep(for: .milliseconds(150))
      await #expect(throws: XVPOfflineCache.Failure.busy) {
        try await second.download(resource("clip"), for: "new")
      }
      try await second.removeAll()
      await #expect(throws: CancellationError.self) { try await job.value }
      #expect(try await second.entries().isEmpty)
      try await second.removeAll()
    }
  }
#endif
