import Foundation
import Synchronization
import Testing
import XVPBridge

@testable import XVP

/// Everything that a download reported, once it is over.
private struct Transcript: Sendable {
  var answer: Answer?
  var body = Data()
  var end: Progressed?

  var isFinished: Bool { if case .finished = end { true } else { false } }
  var cause: XVPCause? { if case .broke(let cause, _) = end { cause } else { nil } }
}

private func fetch(
  _ address: String, _ range: ClosedRange<UInt64>? = nil, reason: Fetch.Reason = .media,
  isHeaderOnly: Bool = false, isAnonymous: Bool = false, patience: Duration? = .seconds(5)
) -> Fetch {
  Fetch(
    id: 1, address: address, range: range, reason: reason, isHeaderOnly: isHeaderOnly,
    isFresh: false, isAnonymous: isAnonymous, patience: patience)
}

private func run(_ loader: some Downloader, _ fetch: Fetch) async -> Transcript {
  let (stream, continuation) = AsyncStream<Progressed>.makeStream()
  let download = loader.start(fetch) { progress in
    continuation.yield(progress)
    switch progress {
    case .finished, .broke: continuation.finish()
    default: break
    }
  }
  var transcript = Transcript()
  for await progress in stream {
    switch progress {
    case .responded(let answer): transcript.answer = answer
    case .received(let data): transcript.body += data
    case .finished, .broke: transcript.end = progress
    }
  }
  _ = download
  return transcript
}

@Suite struct LoaderTests {
  private let media = Data((0..<1_500_000).map { UInt8(truncatingIfNeeded: $0 / 7) })

  private func loader(
    _ url: URL, headers: [String: String] = [:], prepare: WebTransport.Prepare? = nil
  ) -> Loader {
    Loader(
      source: url, web: WebTransport(headers: headers, origin: Origin(url), prepare: prepare))
  }

  private func temporaryFile(_ data: Data, _ name: String = "film.mp4") throws -> URL {
    let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    let url = folder.appending(path: name)
    try FileManager.default.createDirectory(
      at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
    try data.write(to: url)
    return url
  }

  @Test func aPartOfAFileOnAServerComesWithItsPlaceAndVersion() async throws {
    let media = media
    let server = try await MediaServer { .file(media, for: $0) }
    let film = server.url.appending(path: "film.mp4")
    let result = await run(loader(film), fetch(film.absoluteString, 100...299_999))
    #expect(result.answer?.status == 206)
    #expect(result.answer?.length == 299_900)
    #expect(result.answer?.range == "bytes 100-299999/1500000")
    #expect(result.answer?.version == "\"1500000\"")
    #expect(result.answer?.address == film.absoluteString)
    #expect(result.answer?.isNearby == false)
    #expect(result.body == media[100...299_999])
    #expect(result.isFinished)
    #expect(server.requests.first?.headers["accept-encoding"] == "identity")
  }

  @Test func aDiskAnswersAsAServerWould() async throws {
    let film = try temporaryFile(media)
    defer { try? FileManager.default.removeItem(at: film.deletingLastPathComponent()) }
    let loader = loader(film)
    let part = await run(loader, fetch(film.absoluteString, 600_000...1_300_000))
    #expect(part.answer?.status == 206)
    #expect(part.answer?.range == "bytes 600000-1300000/1500000")
    #expect(part.answer?.isNearby == true)
    #expect(part.body == media[600_000...1_300_000])
    let tail = await run(loader, fetch(film.absoluteString, 1_499_990...9_999_999))
    #expect(tail.answer?.range == "bytes 1499990-1499999/1500000")
    #expect(tail.body == media.suffix(10))
    let past = await run(loader, fetch(film.absoluteString, 1_500_000...1_600_000))
    #expect(past.answer?.status == 416)
    #expect(past.body.isEmpty)
    let whole = await run(loader, fetch(film.absoluteString))
    #expect(whole.answer?.status == 200)
    #expect(whole.body == media)
    let head = await run(loader, fetch(film.absoluteString, isHeaderOnly: true))
    #expect(head.answer?.length == 1_500_000)
    #expect(head.body.isEmpty && head.isFinished)
    let missing = film.deletingLastPathComponent().appending(path: "none.mp4")
    #expect(await run(loader, fetch(missing.absoluteString)).answer?.status == 404)
  }

  @Test func aManifestCannotReadOtherFiles() async throws {
    let film = try temporaryFile(media, "show/index.m3u8")
    defer { try? FileManager.default.removeItem(at: film.deletingLastPathComponent()) }
    let other = try temporaryFile(media)
    defer { try? FileManager.default.removeItem(at: other.deletingLastPathComponent()) }
    #expect(await run(loader(film), fetch(other.absoluteString)).cause == .refused)
    let climbing = film.deletingLastPathComponent().absoluteString + "../../etc/hosts"
    #expect(await run(loader(film), fetch(climbing)).cause == .refused)
    let server = URL(string: "https://example.invalid/index.m3u8")!
    #expect(await run(loader(server), fetch(film.absoluteString)).cause == .refused)
    #expect(await run(loader(server), fetch("ftp://example.invalid/a.ts")).cause == .refused)
  }

  @Test func bytesOfTheApplicationAreReadWhereRustWantsThem() async throws {
    let media = media
    let stopped = Mutex<[Bool]>([])
    let source = XVPByteSource(length: UInt64(media.count)) { offset, count in
      stopped.withLock { $0.append(XVPByteSource.isReadCancelled) }
      return media[Int(offset)..<Int(offset) + count]
    }
    var loader = loader(Loader.supplied)
    loader.bytes = source
    let address = Loader.supplied.absoluteString
    let result = await run(loader, fetch(address, 1000...700_000))
    #expect(result.body == media[1000...700_000])
    #expect(stopped.withLock { $0 } == [false, false])
  }

  @Test func ownHeadersStayWithTheServerOfTheSource() async throws {
    let other = try await MediaServer { .file(Data("key".utf8), for: $0) }
    let target = other.url.appending(path: "key").absoluteString
    let server = try await MediaServer { request in
      request.path == "/away"
        ? .status(302, headers: ["Location": target]) : .file(Data("own".utf8), for: request)
    }
    let loader = loader(server.url, headers: ["X-Token": "secret"])
    let own = await run(loader, fetch(server.url.appending(path: "own").absoluteString))
    #expect(own.body == Data("own".utf8))
    #expect(server.requests.last?.headers["x-token"] == "secret")
    let away = await run(loader, fetch(server.url.appending(path: "away").absoluteString))
    #expect(away.body == Data("key".utf8))
    #expect(away.answer?.address == target)
    _ = await run(loader, fetch(target))
    #expect(other.requests.count == 2)
    #expect(other.requests.allSatisfy { $0.headers["x-token"] == nil })
    let quiet = fetch(server.url.absoluteString, isAnonymous: true)
    _ = await run(loader, quiet)
    #expect(server.requests.last?.headers["x-token"] == nil)
  }

  @Test func whatAnApplicationAddsStaysWithTheServerItWasFor() async throws {
    let other = try await MediaServer { .file(Data("other".utf8), for: $0) }
    let target = other.url.appending(path: "film").absoluteString
    let server = try await MediaServer { request in
      switch request.path {
      case "/away": .status(302, headers: ["Location": target])
      case "/near": .status(302, headers: ["Location": "/own"])
      default: .file(Data("own".utf8), for: request)
      }
    }
    let loader = loader(server.url, headers: ["X-Token": "old"]) { request, _ in
      var request = request
      for name in ["X-Token", "X-Signed", "Cookie"] {
        request.setValue("a=secret", forHTTPHeaderField: name)
      }
      request.setValue("gzip", forHTTPHeaderField: "Accept-Encoding")
      return request
    }
    let near = await run(loader, fetch(server.url.appending(path: "near").absoluteString))
    #expect(near.body == Data("own".utf8))
    #expect(server.requests.last?.headers["x-signed"] == "a=secret")
    #expect(server.requests.last?.headers["x-token"] == "a=secret")
    let away = await run(loader, fetch(server.url.appending(path: "away").absoluteString, 0...2))
    #expect(away.body == Data("oth".utf8))
    let received = try #require(other.requests.last?.headers)
    #expect(received.values.allSatisfy { !$0.contains("secret") && $0 != "old" })
    #expect(received["range"] == "bytes=0-2")
    #expect(received["accept-encoding"] == "identity")
  }

  @Test(arguments: [
    ("https://a.test/film", "https://b.test/film", true),
    ("http://a.test/film", "http://a.test:8080/film", true),
    ("http://a.test/film", "HTTPS://b.test/film", true),
    ("https://a.test/film", "http://a.test/film", false),
    ("https://a.test/film", "file:///etc/hosts", false),
    ("http://a.test/film", "ftp://a.test/film", false),
  ]) func aServerCannotSendAViewerToAPlaceWithLessProtection(
    from: String, to: String, isAllowed: Bool
  ) throws {
    let from = try #require(URL(string: from).flatMap(Origin.init))
    let to = URL(string: to).flatMap(Origin.init)
    #expect(to.map(from.mayLead) ?? false == isAllowed)
  }

  @Test func aRedirectToAnotherSchemeIsAnAnswerAndNotFollowed() async throws {
    let server = try await MediaServer { _ in
      .status(302, headers: ["Location": "ftp://127.0.0.1/film.mp4"])
    }
    let address = server.url.appending(path: "film.mp4").absoluteString
    let transcript = await run(loader(server.url), fetch(address))
    #expect(transcript.answer?.status == 302)
  }

  @Test func anApplicationCanSignEveryRequest() async throws {
    let server = try await MediaServer { .file(Data("ok".utf8), for: $0) }
    let signed = loader(server.url) { request, reason in
      try await Task.sleep(for: .milliseconds(5))
      var request = request
      request.setValue("\(reason)", forHTTPHeaderField: "X-Signed")
      return request
    }
    let result = await run(signed, fetch(server.url.absoluteString, reason: .key))
    #expect(result.body == Data("ok".utf8))
    #expect(server.requests.last?.headers["x-signed"] == "key")
    let failing = loader(server.url) { _, _ in throw URLError(.userAuthenticationRequired) }
    #expect(
      await run(failing, fetch(server.url.absoluteString)).cause == .refused)
    #expect(server.requests.count == 1)
  }

  @Test(arguments: [
    (URLError.Code.serverCertificateUntrusted, "certificate of the server" as String?),
    (.serverCertificateHasBadDate, "certificate of the server"),
    (.userAuthenticationRequired, "login"),
    (.clientCertificateRequired, "login"),
    (.appTransportSecurityRequiresSecureConnection, "blocks http"),
    // The address is to blame, and Rust says so.
    (.unsupportedURL, nil),
  ]) func aRefusedRequestSaysWhatWasWrong(code: URLError.Code, words: String?) {
    guard case .broke(.refused, let text) = Progressed(brokenBy: URLError(code)) else {
      Issue.record("is not refused")
      return
    }
    #expect(text?.contains(words ?? "") == words.map { _ in true })
  }

  @MainActor @Test func anErrorNamesTheRequestThatCouldNotBePrepared() async throws {
    struct Ended: LocalizedError { var errorDescription: String? { "The token 1234 ended." } }
    var source = MediaSource(URL(string: "https://films.invalid/film.mp4")!)
    func message() async -> String? {
      do {
        try await Player.undisturbed().open(source)
        return nil
      } catch {
        #expect(error.reason == .invalidSource)
        return error.message
      }
    }
    source.prepareRequest = { _, _ in throw Ended() }
    #expect(await message() == "The prepareRequest of the source failed.")
    // Nobody may open this address, whoever asks.
    source.prepareRequest = { request, _ in
      var request = request
      request.url = URL(string: "films:/film.mp4")
      return request
    }
    #expect(await message() == "The source needs an address that is not allowed.")
  }

  @Test func silenceIsATimeoutAndACutIsALoss() async throws {
    let media = media
    let server = try await MediaServer { request in
      var response = MediaServer.Response.file(media, for: request)
      if request.path == "/silent" { response.delay = .seconds(3) } else { response.cut = 1000 }
      return response
    }
    let loader = loader(server.url)
    async let silent = run(
      loader,
      fetch(server.url.appending(path: "silent").absoluteString, patience: .milliseconds(300)))
    async let cut = run(loader, fetch(server.url.appending(path: "cut").absoluteString))
    let nowhere = await run(loader, fetch("http://127.0.0.1:1/none"))
    #expect(await silent.cause == .timeout)
    #expect(await cut.cause == .lost)
    #expect(nowhere.cause == .lost)
  }

  @Test func aCancelledDownloadStopsTheServer() async throws {
    let media = media
    let server = try await MediaServer { request in
      var response = MediaServer.Response.file(media, for: request)
      response.speed = 200_000
      return response
    }
    let received = Mutex(0)
    let download = loader(server.url).start(fetch(server.url.absoluteString)) { progress in
      if case .received(let data) = progress { received.withLock { $0 += data.count } }
    }
    try await Task.sleep(for: .milliseconds(300))
    download.cancel()
    try await Task.sleep(for: .milliseconds(100))
    let before = received.withLock { $0 }
    try await Task.sleep(for: .milliseconds(300))
    #expect(received.withLock { $0 } == before)
    #expect(before < media.count / 2)
  }

  @Test(arguments: [
    ("120", 120.0), ("Thu, 24 Dec 2026 04:21:30 GMT", 90.0), ("soon", nil), ("-5", nil),
  ])
  func aServerSaysHowLongToWait(text: String, seconds: Double?) {
    let wait = Answer.wait(text, since: "Thu, 24 Dec 2026 04:20:00 GMT")
    #expect(wait == seconds.map { .seconds($0) })
  }
}
