#if !os(tvOS)
  import CommonCrypto
  import Foundation
  import Synchronization
  import Testing

  @testable import XVP

  /// Downloads from a real server into a folder, stops anywhere, and plays without the server.
  @Suite(.serialized) @MainActor struct DownloadsTests {
    private struct Stalled: Error, CustomStringConvertible {
      let description: String
    }

    /// A folder that is gone after the test.
    private final class Folder: Sendable {
      let url = FileManager.default.temporaryDirectory.appending(
        path: UUID().uuidString, directoryHint: .isDirectory)

      @MainActor func open(prepare: RequestPreparation? = nil) -> Downloads {
        Self.open(url, prepare: prepare)
      }

      /// The same without a second process.
      @MainActor static func open(_ url: URL, prepare: RequestPreparation? = nil) -> Downloads {
        Downloads(in: url, configuration: .ephemeral, prepareRequest: prepare)
      }

      deinit { try? FileManager.default.removeItem(at: url) }
    }

    /// What a server has, and whether it gives that out.
    private final class Shelf: Sendable {
      private struct State {
        var files: StreamMaker.Files
        var isClosed = false
      }
      private let state: Mutex<State>

      init(_ files: StreamMaker.Files) { state = Mutex(State(files: files)) }

      func close() { state.withLock { $0.isClosed = true } }
      func replace(_ files: StreamMaker.Files) { state.withLock { $0.files = files } }

      func answer(_ request: MediaServer.Request) -> MediaServer.Response {
        let path = String(request.path.dropFirst().prefix { $0 != "?" })
        return state.withLock { state in
          if state.isClosed { return .status(503) }
          guard let file = state.files[path] else { return .status(404) }
          return .file(file, for: request)
        }
      }
    }

    private func wait(
      _ item: Downloads.Item, seconds: Double = 20, until isTrue: (Downloads.Item) -> Bool
    ) async throws {
      let deadline = ContinuousClock.now + .seconds(seconds)
      while !isTrue(item) {
        guard ContinuousClock.now < deadline else {
          throw Stalled(description: "\(item.state) at \(item.progress)")
        }
        try await Task.sleep(for: .milliseconds(5))
      }
    }

    private func finish(_ item: Downloads.Item) async throws {
      try await wait(item) { item in
        if case .failed = item.state { return true }
        return item.state == .finished
      }
      if case .failed(let error) = item.state { throw error }
    }

    /// Play the item with every picture at the right time.
    private func watch(_ item: Downloads.Item, to end: Double) async throws {
      let player = Player.undisturbed()
      defer { player.close() }
      try await player.open(item.source)
      let theater = try Theater(player)
      defer { theater.close() }
      for time in [0.05, end / 2 + 0.05, end - 0.7] {
        try await player.seek(to: time)
        let expected = StreamMaker.level(at: time)
        var shown: UInt8?
        for _ in 0..<100 where shown != expected {
          if case .samples(let layer) = player.route?.surface {
            shown = try? PlayerEngineTests.gray(layer)
          }
          try await Task.sleep(for: .milliseconds(20))
        }
        #expect(shown == expected, "The picture at \(time)")
      }
      player.play()
      let deadline = ContinuousClock.now + .seconds(20)
      while player.status != .ended {
        if case .failed(let error) = player.status { throw error }
        guard ContinuousClock.now < deadline else {
          throw Stalled(description: "\(player.status) at \(player.currentTime)")
        }
        try await Task.sleep(for: .milliseconds(20))
      }
    }

    /// Every file below a folder, without what the application writes for itself.
    private func files(_ folder: URL) -> [String: Data] {
      let paths = FileManager.default.enumerator(atPath: folder.path(percentEncoded: false))
      var files: [String: Data] = [:]
      while let path = paths?.nextObject() as? String {
        let parts = path.split(separator: "/")
        guard parts.count == 3, parts[1] == "media" else { continue }
        files[String(parts[2])] = try? Data(contentsOf: folder.appending(path: path))
      }
      return files
    }

    private static func film(seconds: Double = 12) async throws -> Data {
      let file = FileManager.default.temporaryDirectory.appending(path: "\(UUID()).mp4")
      defer { try? FileManager.default.removeItem(at: file) }
      try await StreamMaker(duration: seconds).film(to: file)
      return try Data(contentsOf: file)
    }

    /// The same stream with a key for its picture.
    private static func locked() async throws -> StreamMaker.Files {
      var files = try await StreamMaker().files()
      let key = Data((0..<16).map { UInt8($0 * 7) })
      let start = Data(repeating: 9, count: 16)
      files["v0/film.key"] = key
      for (name, file) in files where name.hasPrefix("v0/") && name.hasSuffix(".m4s") {
        var locked = Data(count: file.count + 16)
        var count = 0
        let room = locked.count
        let status = locked.withUnsafeMutableBytes { locked in
          file.withUnsafeBytes { file in
            key.withUnsafeBytes { key in
              start.withUnsafeBytes { start in
                CCCrypt(
                  CCOperation(kCCEncrypt), CCAlgorithm(kCCAlgorithmAES),
                  CCOptions(kCCOptionPKCS7Padding), key.baseAddress, 16, start.baseAddress,
                  file.baseAddress, file.count, locked.baseAddress, room, &count)
              }
            }
          }
        }
        #expect(status == kCCSuccess)
        files[name] = locked.prefix(count)
      }
      let list = String(decoding: files["v0/index.m3u8"]!, as: UTF8.self)
      let iv = start.map { String(format: "%02x", $0) }.joined()
      let lock = "#EXT-X-KEY:METHOD=AES-128,URI=\"film.key\",IV=0x\(iv)\n#EXTINF"
      files["v0/index.m3u8"] = Data(
        list.replacing("#EXTINF", with: lock, maxReplacements: 1).utf8)
      return files
    }

    // MARK: Without a network

    @Test(arguments: ["film", "stream", "locked"])
    func whatIsDownloadedPlaysWithoutAServer(_ kind: String) async throws {
      let files: StreamMaker.Files =
        switch kind {
        case "film": ["film.mp4": try await Self.film()]
        case "stream": try await StreamMaker().files()
        default: try await Self.locked()
        }
      let shelf = Shelf(files)
      let server = try await MediaServer { shelf.answer($0) }
      let folder = Folder()
      let address = server.url.appending(path: kind == "film" ? "film.mp4" : "index.m3u8")
      do {
        let downloads = folder.open()
        let item = downloads.add(address, title: "A film")
        try await finish(item)
        #expect(item.progress == 1)
        #expect(item.receivedBytes == item.totalBytes)
      }
      shelf.close()
      let count = server.requests.count
      // The next start of the application, and nobody answers any more.
      let downloads = folder.open()
      let item = try #require(downloads.items.first)
      #expect(item.state == .finished)
      #expect(item.progress == 1)
      #expect(item.title == "A film")
      try await watch(item, to: 12)
      #expect(server.requests.count == count)
    }

    @Test(arguments: ["master.m3u8", "manifest.mpd"])
    func aStreamHasOneQualityAndTheWishedLanguages(_ manifest: String) async throws {
      var files: StreamMaker.Files = [:]
      for name in [
        "english.m3u8", "english.mp4", "german.m3u8", "german.mp4", "high.m3u8", "high.mp4",
        "low.m3u8", "low.mp4", "manifest.mpd", "master.m3u8", "tiles.jpg", "words.m3u8",
        "words.vtt",
      ] {
        let file = try #require(Bundle.module.url(forResource: name, withExtension: nil))
        files[name] = try Data(contentsOf: file)
      }
      let shelf = Shelf(files)
      let server = try await MediaServer { shelf.answer($0) }
      let folder = Folder()
      let downloads = folder.open()
      let options = Downloads.Options(
        maximumHeight: 100, audioLanguages: ["de"], subtitleLanguages: ["en"])
      let item = downloads.add(server.url.appending(path: manifest), options: options)
      try await finish(item)
      shelf.close()
      let count = server.requests.count
      #expect(!server.requests.contains { $0.path.contains("high.mp4") })
      let player = Player.undisturbed()
      defer { player.close() }
      try await player.open(item.source)
      #expect(player.audioTracks.map(\.language) == ["de"])
      #expect(player.subtitleTracks.map(\.language) == ["en"])
      try await player.seek(to: 11)
      player.play()
      let deadline = ContinuousClock.now + .seconds(10)
      while player.status != .ended, ContinuousClock.now < deadline {
        try await Task.sleep(for: .milliseconds(20))
      }
      #expect(player.status == .ended)
      #expect(player.pictureSize?.height == 90)
      #expect(server.requests.count == count)
    }

    @Test(arguments: ["film.mp4", "index.m3u8"])
    func aDownloadWhoseFilesAreGoneAsksNoServer(_ name: String) async throws {
      var files = try await StreamMaker().files()
      files["film.mp4"] = try await Self.film()
      let shelf = Shelf(files)
      let server = try await MediaServer { shelf.answer($0) }
      let folder = Folder()
      let downloads = folder.open()
      let item = downloads.add(server.url.appending(path: name))
      try await finish(item)
      let count = server.requests.count
      let source = item.source
      try FileManager.default.removeItem(at: folder.url)
      for source in [source, item.source] {
        let player = Player.undisturbed()
        let error = await #expect(throws: PlaybackError.self) { try await player.open(source) }
        #expect(error?.reason == .missing)
      }
      #expect(server.requests.count == count)
    }

    /// The sources of the queue are older than the files.
    @Test(arguments: ["film.mp4", "index.m3u8"])
    func aQueueFindsWhatWasStoredInTheMeantime(_ name: String) async throws {
      var files = try await StreamMaker().files()
      files["film.mp4"] = try await Self.film()
      files["gone.mp4"] = files["film.mp4"]
      let shelf = Shelf(files)
      let server = try await MediaServer { shelf.answer($0) }
      let folder = Folder()
      let downloads = folder.open(prepare: { request, _ in request })
      let item = downloads.add(server.url.appending(path: name))
      let gone = downloads.add(server.url.appending(path: "gone.mp4"))
      let source = item.source
      let player = Player.undisturbed()
      player.isMuted = true
      defer { player.close() }
      let queue = PlaybackQueue([.init(item.source), .init(gone.source)], player: player)
      #expect(!queue.items[0].source.isNearby)
      try await finish(item)
      try await finish(gone)
      gone.remove()
      while FileManager.default.fileExists(atPath: gone.folder.media.path(percentEncoded: false)) {
        try await Task.sleep(for: .milliseconds(5))
      }
      /// The queue can ask for the second item before the first one is over.
      func requests(ofGone isGone: Bool) -> Int {
        server.requests.count { ($0.path == "/gone.mp4") == isGone }
      }
      let (count, countOfGone) = (requests(ofGone: false), requests(ofGone: true))
      #expect(try await queue.next())
      try await player.seek(to: 9)
      #expect(requests(ofGone: false) == count)
      // Both downloads have AAC. Changing its sound must keep using the stored bytes.
      #expect(player.canChangeSound)
      player.equalizer = .dialogue
      try await player.seek(to: 10)
      #expect(player.activeRoute == .engine && player.handover == nil)
      #expect(requests(ofGone: false) == count)
      player.equalizer = nil
      // This one is on the server only.
      #expect(try await queue.next())
      #expect(requests(ofGone: true) > countOfGone)
      // AVPlayer cannot play from the files, but it still can from the server.
      var options = PlaybackOptions()
      options.route = .system
      try await player.open(source, options: options)
      #expect(player.activeRoute == .system)
    }

    @Test func aDownloadCanHaveSubtitlesOfItsOwn() async throws {
      let shelf = Shelf(try await StreamMaker().files())
      let server = try await MediaServer { shelf.answer($0) }
      let folder = Folder()
      let downloads = folder.open()
      let item = downloads.add(server.url.appending(path: "index.m3u8"))
      try await finish(item)
      let words = folder.url.appending(path: "own.srt")
      try Data("1\n00:00:00,000 --> 00:00:09,000\nHello\n\n".utf8).write(to: words)
      var source = item.source
      source.subtitles = [SubtitleFile(words, language: "en")]
      let player = Player.undisturbed()
      defer { player.close() }
      try await player.open(source)
      player.selectedSubtitleTrack = player.subtitleTracks.first
      try await wait(item) { _ in player.cues.map(\.text) == ["Hello"] }
    }

    @Test func aFinishedItemNeedsNoDownloads() async throws {
      let film = try await Self.film()
      let server = try await MediaServer { .file(film, for: $0) }
      let folder = Folder()
      var downloads: Downloads? = folder.open()
      let item = try #require(downloads).add(server.url.appending(path: "film.mp4"))
      try await finish(item)
      let count = server.requests.count
      downloads = nil
      try await watch(item, to: 12)
      #expect(server.requests.count == count)
    }

    // MARK: A process can end at any moment

    /// Copies the folder at each request, which is what a process leaves behind that ends there.
    private final class Camera: Sendable {
      let folder: Folder
      let pictures = Folder()
      private let count = Mutex(0)

      init(_ folder: Folder) { self.folder = folder }

      func shoot() {
        let number = count.withLock { count in
          count += 1
          return count
        }
        let files = FileManager.default
        try? files.createDirectory(at: pictures.url, withIntermediateDirectories: true)
        let picture = pictures.url.appending(path: "\(number)")
        // A file can get its name while this copies, which ends the copy in the middle.
        while (try? files.copyItem(at: folder.url, to: picture)) == nil {
          try? files.removeItem(at: picture)
        }
      }

      var all: [URL] {
        (1...count.withLock { $0 }).map { pictures.url.appending(path: "\($0)") }
      }
    }

    @Test(arguments: ["film", "locked"])
    func aDownloadGoesOnFromEveryRequest(_ kind: String) async throws {
      var files = try await Self.locked()
      if kind == "film" {
        // Three pieces.
        files = ["film.mp4": try await Self.film() + Data(count: 34 << 20)]
      }
      let shelf = Shelf(files)
      let folder = Folder()
      let camera = Camera(folder)
      let server = try await MediaServer { request in
        camera.shoot()
        return shelf.answer(request)
      }
      let address = server.url.appending(path: kind == "film" ? "film.mp4" : "index.m3u8")
      let first = folder.open()
      try await finish(first.add(address))
      let complete = self.files(folder.url)
      let all = server.requests.count
      #expect(all > 3)
      for picture in camera.all {
        // Half a file, and one that a process was about to name.
        let item = try #require(DownloadFolder.all(in: picture).first)
        let place = DownloadFolder(item, in: picture)
        try? Data(count: 10).write(to: place.media.appending(path: "half_a_file"))
        let stored = Set(self.files(picture).keys)
        let before = server.requests.count
        let downloads = Folder.open(picture)
        try await finish(try #require(downloads.items.first))
        #expect(self.files(picture) == complete)
        // What is stored is not loaded again. The manifests are written down with the state.
        let again = server.requests.count - before
        #expect(again <= all - stored.count + 2, "\(again) requests with \(stored.count) files")
        await downloads.worker.close()
      }
    }

    @Test func aFolderWithoutARecordBelongsToNobody() async throws {
      let folder = Folder()
      let orphan = folder.url.appending(components: UUID().uuidString, "media")
      let foreign = folder.url.appending(components: UUID().uuidString)
      try FileManager.default.createDirectory(at: orphan, withIntermediateDirectories: true)
      try FileManager.default.createDirectory(at: foreign, withIntermediateDirectories: true)
      // Another version wrote this.
      try Data("{}".utf8).write(to: foreign.appending(path: "item.json"))
      #expect(folder.open().items.isEmpty)
      let left = try FileManager.default.contentsOfDirectory(atPath: folder.url.path())
      #expect(left == [foreign.lastPathComponent])
    }

    // MARK: What the viewer does

    @Test func aPauseLastsUntilTheViewerGoesOn() async throws {
      let shelf = Shelf(try await StreamMaker().files())
      let holds = Mutex(true)
      let server = try await MediaServer { request in
        // The end of the picture takes its time.
        while request.path.hasSuffix("v0/5.m4s"), holds.withLock({ $0 }) {
          try? await Task.sleep(for: .milliseconds(5))
        }
        return shelf.answer(request)
      }
      let folder = Folder()
      let address = server.url.appending(path: "index.m3u8")
      let progress: Double
      do {
        let downloads = folder.open()
        let item = downloads.add(address)
        try await wait(item) { $0.progress > 0.5 }
        item.pause()
        #expect(item.state == .paused)
        try await Task.sleep(for: .milliseconds(300))
        #expect(item.state == .paused)
        progress = item.progress
        #expect(progress > 0.5 && progress < 1)
        let count = server.requests.count
        try await Task.sleep(for: .milliseconds(300))
        #expect(server.requests.count == count)
      }
      let downloads = folder.open()
      let item = try #require(downloads.items.first)
      #expect(item.state == .paused)
      #expect(item.progress == progress)
      holds.withLock { $0 = false }
      item.resume()
      #expect(item.state == .running)
      try await finish(item)
      // Too late to pause.
      item.pause()
      #expect(item.state == .finished)
    }

    /// A pause loses the part of a file that is there already.
    @Test func progressNeverGoesBack() async throws {
      let film = Data(count: 2_000_000)
      let server = try await MediaServer { request in
        var response = MediaServer.Response.file(film, for: request)
        response.speed = 2_000_000
        return response
      }
      let folder = Folder()
      let downloads = folder.open()
      let item = downloads.add(server.url.appending(path: "film.mp4"))
      try await wait(item) { $0.progress > 0.5 }
      item.pause()
      item.resume()
      var last = item.progress
      try await wait(item) { item in
        #expect(item.progress >= last)
        last = item.progress
        return item.state == .finished
      }
    }

    @Test func aRemovedItemLeavesNothingBehind() async throws {
      let shelf = Shelf(try await StreamMaker().files())
      let server = try await MediaServer { shelf.answer($0) }
      let folder = Folder()
      let downloads = folder.open()
      let first = downloads.add(server.url.appending(path: "index.m3u8"), id: "first")
      let second = downloads.add(server.url.appending(path: "index.m3u8"), id: "second")
      #expect(downloads.items.map(\.id) == ["first", "second"])
      try await wait(first) { $0.progress > 0 }
      first.remove()
      #expect(downloads.items.map(\.id) == ["second"])
      try await finish(second)
      second.remove()
      await downloads.worker.rest()
      let values = try folder.url.resourceValues(forKeys: [.isExcludedFromBackupKey])
      #expect(values.isExcludedFromBackup == true)
      let left = try FileManager.default.contentsOfDirectory(atPath: folder.url.path())
      #expect(left.isEmpty)
    }

    /// The addresses of a stream often end after some minutes.
    @Test func aNewTokenGoesOnWithWhatIsStored() async throws {
      let shelf = Shelf(try await StreamMaker().files())
      let given = Mutex<[String: Int]>([:])
      let server = try await MediaServer { request in
        let token = request.headers["token"]
        if request.path.contains(".m3u8") {
          // A server that does not answer is no reason to wait with the next address.
          if token == "slow" { try? await Task.sleep(for: .seconds(60)) }
          return shelf.answer(request)
        }
        let isRefused = given.withLock { given in
          // The first token ends after two files.
          if token == "slow" || (token == "a" && given.count >= 2) { return true }
          given[request.path, default: 0] += 1
          return false
        }
        return isRefused ? .status(403) : shelf.answer(request)
      }
      let token = Mutex("a")
      let folder = Folder()
      let downloads = folder.open { request, _ in
        var request = request
        request.setValue(token.withLock { $0 }, forHTTPHeaderField: "Token")
        return request
      }
      func add(_ new: String) -> Downloads.Item {
        token.withLock { $0 = new }
        let address = server.url.appending(path: "index.m3u8")
        return downloads.add(
          address.appending(queryItems: [.init(name: "token", value: new)]), id: "film")
      }
      let item = add("a")
      try await wait(item) { $0.state != .running }
      guard case .failed(.source(let error)) = item.state else {
        throw Stalled(description: "\(item.state)")
      }
      #expect(error.reason == .refused(status: 403))
      let progress = item.progress
      #expect(progress > 0)
      #expect(add("slow") === item)
      let deadline = ContinuousClock.now + .seconds(20)
      while !server.requests.contains(where: { $0.path.hasSuffix("m3u8?token=slow") }) {
        try #require(ContinuousClock.now < deadline)
        try await Task.sleep(for: .milliseconds(5))
      }
      // Nobody knows the files of the new playlist yet, but the old ones are still there.
      try await Task.sleep(for: .milliseconds(300))
      #expect(item.progress == progress)
      item.pause()
      await downloads.worker.rest()
      let record = try #require(DownloadFolder.all(in: folder.url).first)
      #expect(record.phase == .paused)
      #expect(record.progress.fraction == progress)
      #expect(add("b") === item)
      #expect(downloads.items.count == 1)
      try await finish(item)
      #expect(given.withLock { $0.values.allSatisfy { $0 == 1 } })
    }

    @Test func aPlaylistThatChangesBetweenTwoTriesFindsItsFiles() async throws {
      let files = try await StreamMaker().files()
      let shelf = Shelf(files)
      let isBroken = Mutex(true)
      let server = try await MediaServer { request in
        if request.path.contains("v0/4.m4s"), isBroken.withLock({ $0 }) { return .status(403) }
        return shelf.answer(request)
      }
      let folder = Folder()
      let downloads = folder.open()
      let item = downloads.add(server.url.appending(path: "index.m3u8"), id: "film")
      try await wait(item) { if case .failed = $0.state { true } else { false } }
      let stored = self.files(folder.url).keys.filter { $0.hasSuffix(".m4s") }.count
      #expect(stored > 0)
      // All addresses have another token and another folder now.
      isBroken.withLock { $0 = false }
      var moved: StreamMaker.Files = [:]
      for (name, file) in files {
        var file = file
        if name.hasSuffix(".m3u8") {
          let text = String(decoding: file, as: UTF8.self)
          file = Data(
            text.replacing(".m4s", with: ".m4s?token=2").replacing(".mp4", with: ".mp4?token=2")
              .replacing("/index.m3u8", with: "/index.m3u8?token=2").utf8)
        }
        moved["next/\(name)"] = file
      }
      shelf.replace(moved)
      let before = server.requests.count
      downloads.add(server.url.appending(path: "next/index.m3u8"), id: "film")
      try await finish(item)
      let again = server.requests.dropFirst(before).filter { $0.path.contains(".m4s") }.count
      let segments = files.keys.filter { $0.hasSuffix(".m4s") }.count
      #expect(again == segments - stored)
      shelf.close()
      try await watch(item, to: 12)
    }

    /// Many servers make their playlists on request, at addresses that say nothing.
    @Test func aLongPlaylistNeedsNoEndingAndNoParts() async throws {
      var list = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-PLAYLIST-TYPE:VOD\n"
      let token = String(repeating: "a", count: 500)
      for index in 0..<10 { list += "#EXTINF:4,\n\(index).ts?token=\(token)\n" }
      let playlist = Data((list + "#EXT-X-ENDLIST\n").utf8)
      #expect(playlist.count > 4096)
      let server = try await MediaServer { request in
        MediaServer.Response(body: request.path == "/watch" ? playlist : Data(count: 100))
      }
      let folder = Folder()
      let downloads = folder.open()
      try await finish(downloads.add(server.url.appending(path: "watch")))
    }

    // MARK: What cannot be stored

    @Test func whatCannotBeStoredSaysWhy() async throws {
      var files = try await StreamMaker().files()
      let list = String(decoding: files["v0/index.m3u8"]!, as: UTF8.self)
      files["live.m3u8"] = Data(
        list.replacing("#EXT-X-ENDLIST\n", with: "").replacing(
          "#EXT-X-PLAYLIST-TYPE:VOD\n", with: ""
        )
        .utf8)
      let lock =
        "#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://a\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n"
      files["protected.m3u8"] = Data(list.replacing("#EXTINF", with: lock + "#EXTINF").utf8)
      files["parts.m3u8"] = Data(
        "#EXTM3U\n#EXTINF:4,\n#EXT-X-BYTERANGE:100@0\nwhole.mp4\n#EXT-X-ENDLIST\n".utf8)
      let film = try await Self.film()
      let shelf = Shelf(files)
      let server = try await MediaServer { request in
        if request.path == "/whole.mp4" { return MediaServer.Response(body: film) }
        if request.path == "/huge.mp4" { return MediaServer.Response(body: Data(count: 40 << 20)) }
        return shelf.answer(request)
      }
      let downloads = Folder().open()
      for (name, error) in [
        ("live.m3u8", DownloadError.live), ("protected.m3u8", .protected), ("whole.mp4", .noParts),
        ("huge.mp4", .noParts), ("parts.m3u8", .noParts),
      ] {
        let item = downloads.add(server.url.appending(path: name))
        try await wait(item) { $0.state != .running }
        #expect(item.state == .failed(error), "\(name)")
      }
      let file = downloads.add(URL(filePath: "/etc/hosts"))
      try await wait(file) { $0.state != .running }
      guard case .failed(.source(let error)) = file.state else {
        throw Stalled(description: "\(file.state)")
      }
      #expect(error.reason == .invalidSource)
    }

    #if os(macOS)
      /// A disk with 12 MB, which is gone after the test.
      private final class SmallDisk {
        let url = FileManager.default.temporaryDirectory.appending(path: "\(UUID())")
        private let image: URL

        init() throws {
          image = url.appendingPathExtension("dmg")
          try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
          let path = image.path(percentEncoded: false)
          try Self.run(["create", "-quiet", "-size", "12m", "-fs", "HFS+", path])
          try Self.run(
            [
              "attach", "-quiet", "-nobrowse", "-mountpoint", url.path(percentEncoded: false), path,
            ])
        }

        deinit {
          try? Self.run(["detach", "-quiet", "-force", url.path(percentEncoded: false)])
          try? FileManager.default.removeItem(at: image)
          try? FileManager.default.removeItem(at: url)
        }

        private static func run(_ arguments: [String]) throws {
          let process = Process()
          process.executableURL = URL(filePath: "/usr/bin/hdiutil")
          process.arguments = arguments
          try process.run()
          process.waitUntilExit()
          guard process.terminationStatus == 0 else { throw CocoaError(.fileWriteUnknown) }
        }
      }

      @Test func aFilmThatHasNoRoomIsNotEvenBegun() async throws {
        let film = Data(count: 7 << 20)
        let server = try await MediaServer { .file(film, for: $0) }
        let disk = try SmallDisk()
        let filler = disk.url.appending(path: "filler")
        try Data(count: 7 << 20).write(to: filler)
        let downloads = Folder.open(disk.url)
        let item = downloads.add(server.url.appending(path: "film.mp4"))
        try await wait(item) { $0.state != .running }
        #expect(item.state == .failed(.noSpace))
        #expect(server.requests.count == 1)
        // The viewer makes room.
        try FileManager.default.removeItem(at: filler)
        item.resume()
        try await finish(item)
        await downloads.worker.close()
      }

      @Test func aDiskThatFillsUpEndsTheDownloadUntilThereIsRoom() async throws {
        let film = try await Self.film() + Data(count: 5 << 20)
        let disk = try SmallDisk()
        let filler = disk.url.appending(path: "filler")
        let hasFilled = Atomic(false)
        let server = try await MediaServer { request in
          // The room was there when the download looked.
          if request.range?.lowerBound != 0 || (request.range?.count ?? 0) > 1 << 20,
            !hasFilled.exchange(true, ordering: .relaxed)
          {
            FileManager.default.createFile(atPath: filler.path(), contents: nil)
            let handle = try? FileHandle(forWritingTo: filler)
            while (try? handle?.write(contentsOf: Data(count: 1 << 16))) != nil {}
            try? handle?.close()
          }
          return .file(film, for: request)
        }
        let downloads = Folder.open(disk.url)
        let item = downloads.add(server.url.appending(path: "film.mp4"))
        try await wait(item) { $0.state != .running }
        #expect(item.state == .failed(.noSpace))
        // The next process still knows of it.
        #expect(DownloadFolder.all(in: disk.url).map(\.url) == [item.url])
        try FileManager.default.removeItem(at: filler)
        item.resume()
        try await finish(item)
        #expect(item.receivedBytes == Int64(film.count))
        await downloads.worker.close()
      }
    #endif

    // MARK: The system

    /// The session of the system, which has its own process.
    @Test func theSystemLoadsInTheBackground() async throws {
      let shelf = Shelf(try await StreamMaker().files())
      let server = try await MediaServer { shelf.answer($0) }
      let folder = Folder()
      let identifier = "app.xvp.downloads.\(UUID())"
      let downloads = Downloads(
        in: folder.url, configuration: .background(withIdentifier: identifier))
      #expect(downloads.sessionIdentifier == identifier)
      let item = downloads.add(server.url.appending(path: "index.m3u8"))
      // It has its own idea of when, above all on a busy Mac.
      try await wait(item, seconds: 180) { $0.state != .running && $0.state != .waiting }
      #expect(item.state == .finished)
      await downloads.worker.close()
    }

    #if os(macOS)
      /// Leave everything to the system, and end without a word.
      private static func startAndDie(
        _ address: URL, in folder: URL, _ identifier: String, allowsExpensive: Bool = false
      ) async {
        let isAsked = Mutex(false)
        let downloads = Downloads(
          in: folder, configuration: .background(withIdentifier: identifier),
          allowsExpensiveNetworkAccess: allowsExpensive
        ) { request, purpose in
          if purpose == .media { isAsked.withLock { $0 = true } }
          return request
        }
        downloads.add(address)
        while !isAsked.withLock({ $0 }) { try? await Task.sleep(for: .milliseconds(5)) }
        await downloads.worker.rest()
        // The system takes the requests from another process.
        try? await Task.sleep(for: .milliseconds(300))
        kill(getpid(), SIGKILL)
      }

      /// The next process comes while the system still loads, or when it has everything.
      @Test(arguments: [false, true])
      func theNextProcessTakesWhatTheSystemLoaded(_ isLate: Bool) async throws {
        let shelf = Shelf(try await StreamMaker().files())
        let given = Mutex<[String: Int]>([:])
        let server = try await MediaServer { request in
          var response = shelf.answer(request)
          if !request.path.hasSuffix(".m3u8") {
            given.withLock { $0[request.path, default: 0] += 1 }
            response.delay = .seconds(2)
          }
          return response
        }
        let folder = Folder()
        let identifier = "app.xvp.downloads.\(UUID())"
        let address = server.url.appending(path: "index.m3u8")
        await #expect(processExitsWith: .signal(SIGKILL)) {
          [address = address as URL, folder = folder.url as URL, identifier = identifier as String]
          in
          await Self.startAndDie(address, in: folder, identifier)
        }
        // The system asks although nobody is there.
        let deadline = ContinuousClock.now + .seconds(180)
        while given.withLock({ $0.isEmpty }) {
          try #require(ContinuousClock.now < deadline)
          try await Task.sleep(for: .milliseconds(20))
        }
        let before = given.withLock { $0 }
        if isLate { try await Task.sleep(for: .seconds(6)) }
        let downloads = Downloads(
          in: folder.url, configuration: .background(withIdentifier: identifier))
        let item = try #require(downloads.items.first)
        try await wait(item, seconds: 180) { $0.state != .running && $0.state != .waiting }
        #expect(item.state == .finished)
        let after = given.withLock { $0 }
        #expect(after.values.allSatisfy { $0 == 1 }, "\(before) and then \(after)")
        await downloads.worker.close()
      }

      /// The viewer does not want to pay any more, and says so while nobody is there.
      @Test func theNextProcessKeepsToTheNetworksOfItsOwn() async throws {
        let files = try await StreamMaker().files()
        let shelf = Shelf(files)
        let isOver = Mutex(false)
        let setups = Mutex<Set<String>>([])
        let server = try await MediaServer { request in
          // Of what the first process asks for, only the setups come.
          while request.path.hasSuffix(".m4s"), !isOver.withLock({ $0 }) {
            try? await Task.sleep(for: .milliseconds(20))
          }
          if request.path.hasSuffix(".mp4") {
            // The first process is gone by then.
            try? await Task.sleep(for: .seconds(1))
            setups.withLock { _ = $0.insert(request.path) }
          }
          return shelf.answer(request)
        }
        let folder = Folder()
        let identifier = "app.xvp.downloads.\(UUID())"
        let address = server.url.appending(path: "index.m3u8")
        await #expect(processExitsWith: .signal(SIGKILL)) {
          [address = address as URL, folder = folder.url as URL, identifier = identifier as String]
          in
          await Self.startAndDie(address, in: folder, identifier, allowsExpensive: true)
        }
        // However busy the computer is, the system has to have the setups first.
        let count = files.keys.count { $0.hasSuffix(".mp4") }
        let deadline = ContinuousClock.now + .seconds(180)
        while setups.withLock({ $0.count < count }) {
          try #require(ContinuousClock.now < deadline)
          try await Task.sleep(for: .milliseconds(20))
        }
        try await Task.sleep(for: .seconds(2))
        let asked = Mutex<Set<URL?>>([])
        let downloads = Downloads(
          in: folder.url, configuration: .background(withIdentifier: identifier)
        ) { request, _ in
          #expect(!request.allowsExpensiveNetworkAccess)
          asked.withLock { _ = $0.insert(request.url) }
          return request
        }
        let item = try #require(downloads.items.first)
        try await wait(item, seconds: 180) { _ in !asked.withLock { $0.isEmpty } }
        isOver.withLock { $0 = true }
        try await wait(item, seconds: 180) { $0.state != .running && $0.state != .waiting }
        #expect(item.state == .finished)
        let segments = self.files(folder.url).keys.filter { $0.hasSuffix(".m4s") }.count
        #expect(asked.withLock { $0.count { $0?.pathExtension == "m4s" } } == segments)
        // They are paid for.
        #expect(!asked.withLock { $0.contains { $0?.pathExtension == "mp4" } })
        await downloads.worker.close()
      }
    #endif

    /// For example when another viewer signs in.
    @Test func theNextOneWithTheSameNameWaitsForTheFirst() async throws {
      let shelf = Shelf(try await StreamMaker().files())
      let server = try await MediaServer { request in
        var response = shelf.answer(request)
        response.delay = .milliseconds(200)
        return response
      }
      let folder = Folder()
      let identifier = "app.xvp.downloads.\(UUID())"
      func open() -> Downloads {
        Downloads(in: folder.url, configuration: .background(withIdentifier: identifier))
      }
      var downloads: Downloads? = open()
      downloads?.add(server.url.appending(path: "index.m3u8"), id: "first")
      downloads?.add(server.url.appending(path: "index.m3u8"), id: "second").remove()
      // It is gone before or after the next one is there.
      downloads = nil
      downloads = open()
      downloads = open()
      #expect(downloads?.items.map(\.id) == ["first"])
      let item = try #require(downloads?.items.first)
      try await wait(item, seconds: 180) { $0.state != .running && $0.state != .waiting }
      #expect(item.state == .finished)
      await downloads?.worker.close()
    }

    @Test func nothingIsLeftOfDownloadsThatAreGone() async throws {
      var downloads: Downloads? = Folder().open()
      weak let worker = downloads?.worker
      await worker?.rest()
      downloads = nil
      let deadline = ContinuousClock.now + .seconds(10)
      while worker != nil {
        try #require(ContinuousClock.now < deadline)
        try await Task.sleep(for: .milliseconds(5))
      }
    }

    /// The files of an application can be out of reach while the device is locked.
    @Test func aRequestIsKeptWhileItsRecordCannotBeRead() async throws {
      let folder = Folder()
      let address = URL(string: "http://127.0.0.1:9/film.mp4")!
      let fetch = Fetch(
        id: 0, address: address.absoluteString, range: nil, reason: .media, isHeaderOnly: false,
        isFresh: false, isAnonymous: false, patience: nil)
      let session = URLSession(configuration: .ephemeral)
      defer { session.invalidateAndCancel() }
      let tasks = ["locked", "removed"].map { name in
        let errand = Errand(name: name, fetch: fetch, isFile: true)
        let task = session.downloadTask(with: address)
        task.taskDescription = Ticket(errand, in: UUID(), allowsExpensive: false).text
        return task
      }
      let locked = try #require(Ticket(tasks[0])).folder.uuidString
      let place = folder.url.appending(path: locked)
      try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true)
      try Data("?".utf8).write(to: place.appending(path: "item.json"))
      let downloads = folder.open()
      await downloads.worker.adopt(tasks)
      // The removal can finish before adopt returns.
      let deadline = ContinuousClock.now + .seconds(10)
      while tasks[1].state != .completed {
        try #require(ContinuousClock.now < deadline)
        try await Task.sleep(for: .milliseconds(5))
      }
      #expect((tasks[1].error as? URLError)?.code == .cancelled)
      #expect(tasks[0].state == .suspended)
    }

    @Test func whatTheSystemResumesByItselfIsNotLoadedAgain() async throws {
      let media = Data(count: 8_000_000)
      let playlist = Data(
        "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXTINF:4,\n0.ts\n#EXT-X-ENDLIST\n".utf8)
      let server = try await MediaServer { request in
        if request.path.hasSuffix(".m3u8") { return .file(playlist, for: request) }
        var response = MediaServer.Response.file(media, for: request)
        // The first connection for each file breaks in the middle.
        if response.body.count == media.count {
          response.cut = media.count / 2
          response.speed = media.count
        }
        return response
      }
      let downloads = Downloads(
        in: Folder().url,
        configuration: .background(withIdentifier: "app.xvp.downloads.\(UUID())"))
      for name in ["film.mp4", "index.m3u8"] {
        let item = downloads.add(server.url.appending(path: name))
        try await wait(item, seconds: 180) { $0.state != .running && $0.state != .waiting }
        #expect(item.state == .finished)
      }
      for path in ["/film.mp4", "/0.ts"] {
        let asked = server.requests.filter { $0.path == path && $0.range != 0...4095 }
        #expect(asked.map { $0.headers["if-range"] != nil } == [false, true], "\(path)")
      }
      await downloads.worker.close()
    }

    @Test func theApplicationMaySleepOnceTheSystemHasToldEverything() async {
      let downloads = Folder().open()
      let cancelled = Task { await downloads.handleBackgroundEvents() }
      cancelled.cancel()
      await cancelled.value
      let isOver = Mutex(false)
      let events = Task {
        await downloads.handleBackgroundEvents()
        isOver.withLock { $0 = true }
      }
      try? await Task.sleep(for: .milliseconds(50))
      #expect(!isOver.withLock { $0 })
      await downloads.worker.receive(.delivered)
      await events.value
      // The system can also be first.
      await downloads.worker.receive(.delivered)
      await downloads.handleBackgroundEvents()
    }

    @Test func theSystemHasEveryRequestBeforeTheApplicationSleeps() async throws {
      var list = "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-PLAYLIST-TYPE:VOD\n"
      for index in 0..<100 { list += "#EXTINF:4,\n\(index).ts\n" }
      let playlist = Data((list + "#EXT-X-ENDLIST\n").utf8)
      let server = try await MediaServer { request in
        if request.path.hasSuffix(".m3u8") { return .file(playlist, for: request) }
        try? await Task.sleep(for: .seconds(20))
        return .status(503)
      }
      let asked = Mutex<[String: Int]>([:])
      let downloads = Folder().open { request, purpose in
        let folder = request.url?.deletingLastPathComponent().lastPathComponent ?? ""
        if purpose == .media { asked.withLock { $0[folder, default: 0] += 1 } }
        return request
      }
      for name in ["first", "second"] {
        downloads.add(server.url.appending(path: "\(name)/index.m3u8"))
      }
      let deadline = ContinuousClock.now + .seconds(10)
      while asked.withLock({ $0.count }) < 2, ContinuousClock.now < deadline {
        try await Task.sleep(for: .milliseconds(5))
      }
      try await Task.sleep(for: .milliseconds(200))
      // Both go on, and a pause would lose little.
      let awake = asked.withLock { $0 }
      #expect(awake.count == 2)
      #expect(awake.values.reduce(0, +) <= 17)
      await downloads.worker.setAsleep(true)
      await downloads.worker.rest()
      #expect(asked.withLock { $0 } == ["first": 100, "second": 100])
      await downloads.worker.close()
    }

    /// A server that is busy says when to come back, and nobody is there at that time.
    @Test func theSystemKnowsWhenToTryAgainWhileTheApplicationSleeps() async throws {
      let playlist = Data("#EXTM3U\n#EXTINF:4,\n0.ts\n#EXT-X-ENDLIST\n".utf8)
      let server = try await MediaServer { request in
        if request.path.hasSuffix(".m3u8") { return .file(playlist, for: request) }
        return .status(503, headers: ["Retry-After": "3600"])
      }
      let downloads = Folder().open()
      downloads.add(server.url.appending(path: "index.m3u8"))
      let deadline = ContinuousClock.now + .seconds(20)
      var start: Date?
      while start == nil {
        try #require(ContinuousClock.now < deadline)
        await downloads.worker.receive(.delivered)
        await downloads.handleBackgroundEvents()
        start = await downloads.worker.session?.allTasks.first?.earliestBeginDate
      }
      let wait = try #require(start).timeIntervalSinceNow
      #expect(wait > 3500 && wait <= 3600)
      await downloads.worker.close()
    }

    @Test func requestsKeepToTheNetworksThatAreAllowed() async throws {
      let server = try await MediaServer { _ in .status(404) }
      let costs = Mutex<[Bool]>([])
      let downloads = Folder().open { request, _ in
        costs.withLock {
          $0.append(request.allowsExpensiveNetworkAccess && request.allowsConstrainedNetworkAccess)
        }
        #expect(request.allowsExpensiveNetworkAccess == request.allowsConstrainedNetworkAccess)
        return request
      }
      try await wait(downloads.add(server.url.appending(path: "a"))) { $0.state != .running }
      downloads.allowsExpensiveNetworkAccess = true
      try await wait(downloads.add(server.url.appending(path: "b"))) { $0.state != .running }
      let all = costs.withLock { $0 }
      #expect(all.first == false)
      #expect(all.last == true)
    }

    @Test func aDownloadTellsTheViewerWhatIsWrong() {
      let errors: [DownloadError] = [
        .live, .protected, .noParts, .noSpace, .notWritten,
        .source(PlaybackError(.network, "")),
      ]
      for language in ["en", "fr", "es", "ar"] {
        let words = errors.map { DownloadLabels.text($0, Locale(identifier: language)) }
        #expect(Set(words).count == errors.count)
      }
    }
  }
#endif
