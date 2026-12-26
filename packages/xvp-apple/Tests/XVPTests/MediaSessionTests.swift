#if os(macOS) || targetEnvironment(simulator)
  import Foundation
  import Network
  import Testing

  @testable import XVP

  private let sessionPort = ProcessInfo.processInfo.environment["XVP_SESSION_PORT"].flatMap(
    UInt16.init)
  private func mediaHost() throws -> URL {
    let port = try #require(sessionPort)
    return try #require(URL(string: "http://127.0.0.1:\(port)"))
  }
  private func reverseHost() throws -> URL {
    let port = try #require(
      ProcessInfo.processInfo.environment["XVP_REVERSE_PORT"].flatMap(UInt16.init))
    return try #require(URL(string: "http://127.0.0.1:\(port)"))
  }
  private func endpoint(_ name: String) throws -> NWEndpoint {
    let raw = try #require(
      ProcessInfo.processInfo.environment["XVP_\(name)_PORT"].flatMap(UInt16.init))
    return .hostPort(host: "127.0.0.1", port: try #require(NWEndpoint.Port(rawValue: raw)))
  }

  extension CodecTests {
    // Keep the failing Foundation routing control separate from the SDK's
    // reverse-proxy path. Both accepting and rejecting proxies must work.
    @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_CONNECT_CONTROL"] == "1"))
    func loopbackConnectControl() async throws {
      let host = try mediaHost()
      for (name, path, status) in [("CONNECT", "tunnel", 200), ("DENY", "direct", 403)] {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        var proxy = ProxyConfiguration(httpCONNECTProxy: try endpoint(name))
        proxy.allowFailover = false
        proxy.matchDomains = ["127.0.0.1"]
        config.proxyConfigurations = [proxy]
        let session = URLSession(configuration: config)
        defer { session.invalidateAndCancel() }
        do {
          let (_, response) = try await session.data(from: host.appending(path: path))
          let code = try #require((response as? HTTPURLResponse)?.statusCode)
          print("XVP CONNECT route=\(name) actual=\(code) expected=\(status)")
          #expect(code == status)
        } catch {
          if name == "CONNECT" { throw error }
        }
      }
    }

    @Test(.enabled(if: sessionPort != nil), arguments: [false, true])
    func isolatedMediaSession(proxy: Bool) async throws {
      let host = try mediaHost()
      let route = proxy ? "reverse" : "direct"
      let session = try XVPMediaSession(
        origin: host, sessionCookies: true, reverseProxy: proxy ? reverseHost() : nil)
      let clip = host.appending(path: "private/clip")
      await #expect(throws: XVPMediaSession.Failure.rejected) {
        try await session.source(for: clip)
      }
      _ = try await session.source(for: host.appending(path: "prime"))
      let source = try await session.source(for: clip)
      // Cookie is scoped to /private. The other route also verifies which
      // socket delivered the file and rejects any received cookie.
      let check = try await session.source(for: host.appending(path: route))
      #expect(check.length == source.length)
      await session.close()
      await #expect(throws: XVPMediaSession.Failure.closed) {
        try await session.source(for: clip)
      }
      for enabled in [false, true] {
        let other = try XVPMediaSession(origin: host, sessionCookies: enabled)
        if !enabled { _ = try await other.source(for: host.appending(path: "prime")) }
        _ = try await other.source(for: host.appending(path: "private/none"))
        await other.close()
      }
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(source, autoplay: true)
      try await wait(player) { player.currentTime > 0.25 && player.progress.videoFrames > 2 }
      #expect(player.progress.audioBuffers > 0)
      player.pause()
      try await player.seek(to: 2)
      #expect(abs(player.currentTime - 2) < 0.1)
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: sessionPort != nil), arguments: ["expired", "retired"])
    func renewedMediaFile(_ grant: String) async throws {
      let host = try mediaHost()
      let session = try XVPMediaSession(origin: host)
      let file = host.appending(path: "finite")
      let first = file.appending(queryItems: [.init(name: "grant", value: grant)])
      let current = file.appending(queryItems: [.init(name: "grant", value: "current")])
      await #expect(throws: XVPMediaSession.Failure.rejected) {
        try await session.source(for: first)
      }
      let source = try await session.source(for: first) {
        await #expect(throws: XVPMediaSession.Failure.busy) {
          try await session.source(for: current)
        }
        return current
      }
      await session.close()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(source, autoplay: true)
      try await wait(player) {
        player.currentTime > 0.25 && player.progress.videoFrames > 2
          && player.progress.audioBuffers > 0
      }
      player.pause()
      try await player.seek(to: 2)
      #expect(abs(player.currentTime - 2) < 0.1)
      try await player.shutdown(timeout: .seconds(2))
    }

    @Test(.enabled(if: sessionPort != nil))
    func mediaRenewalLimits() async throws {
      let host = try mediaHost()
      let session = try XVPMediaSession(origin: host)
      let file = host.appending(path: "finite")
      func link(_ grant: String) -> URL {
        file.appending(queryItems: [.init(name: "grant", value: grant)])
      }
      let expired = link("expired")
      let current = link("current")
      let retired = link("retired")
      let other = try reverseHost()
      for invalid in [
        try #require(URL(string: host.absoluteString + "/%66inite?grant=current")),
        expired, file,
        other.appending(path: "finite").appending(queryItems: [
          .init(name: "grant", value: "current")
        ]), host.appending(path: "direct").appending(queryItems: [.init(name: "x", value: "1")]),
        try #require(URL(string: current.absoluteString + "#fragment")),
      ] {
        await #expect(throws: XVPMediaSession.Failure.invalidOrigin) {
          try await session.source(for: expired) { invalid }
        }
      }
      let proxy = try XVPMediaSession(origin: host, reverseProxy: other)
      await #expect(throws: XVPMediaSession.Failure.invalidOrigin) {
        try await proxy.source(for: expired) { current }
      }
      await proxy.close()
      for target in [link("delayed"), link("moved"), link("absent")] {
        await #expect(throws: XVPMediaSession.Failure.rejected) {
          try await session.source(for: target) {
            Issue.record("Unexpected challenge")
            return current
          }
        }
      }
      await #expect(throws: XVPMediaSession.Failure.rejected) {
        try await session.source(for: expired) { retired }
      }
      await #expect(throws: XVPMediaSession.Failure.tooLarge) {
        try await session.source(for: expired, maxBytes: 1024) { current }
      }
      let cancelled = Task {
        try await session.source(for: expired) {
          withUnsafeCurrentTask { $0?.cancel() }
          return current
        }
      }
      await #expect(throws: CancellationError.self) { try await cancelled.value }
      await #expect(throws: XVPMediaSession.Failure.closed) {
        try await session.source(for: expired) {
          await session.close()
          return current
        }
      }
    }

    @Test(.enabled(if: sessionPort != nil))
    func mediaSessionLimits() async throws {
      let host = try mediaHost()
      let session = try XVPMediaSession(origin: host)
      let direct = host.appending(path: "direct")
      let reverse = try reverseHost()
      for invalid in [
        host, reverse.appending(path: "subdir"),
        reverse.appending(queryItems: [URLQueryItem(name: "q", value: "1")]),
      ] {
        #expect(throws: XVPMediaSession.Failure.invalidOrigin) {
          try XVPMediaSession(origin: host, reverseProxy: invalid)
        }
      }
      let secure = try #require(URL(string: "https://media.example.invalid"))
      #expect(throws: XVPMediaSession.Failure.invalidOrigin) {
        try XVPMediaSession(origin: secure, reverseProxy: reverse)
      }
      let denied = try XVPMediaSession(origin: host, reverseProxy: reverse)
      let query = host.appending(path: "reverse").appending(queryItems: [
        URLQueryItem(name: "q", value: "1")
      ])
      await #expect(throws: XVPMediaSession.Failure.invalidOrigin) {
        try await denied.source(for: query)
      }
      await #expect(throws: XVPMediaSession.Failure.rejected) {
        try await denied.source(for: direct)
      }
      await denied.close()
      for link in [
        "https://example.invalid/", "http://127.0.0.1:1/", "http://example.invalid/",
        host.absoluteString + "/direct#fragment",
      ] {
        let target = try #require(URL(string: link))
        await #expect(throws: XVPMediaSession.Failure.invalidOrigin) {
          try await session.source(for: target)
        }
      }
      await #expect(throws: XVPMediaSession.Failure.rejected) {
        try await session.source(for: host.appending(path: "redirect"))
      }
      for limit in [0, 16 * 1024 * 1024 + 1] {
        await #expect(throws: XVPMediaSession.Failure.invalidLimit) {
          try await session.source(for: direct, maxBytes: limit)
        }
      }
      for route in ["direct", "chunked"] {
        let target = host.appending(path: route)
        await #expect(throws: XVPMediaSession.Failure.tooLarge) {
          try await session.source(for: target, maxBytes: 1024)
        }
      }
      for closing in [false, true] {
        let job = Task { try await session.source(for: host.appending(path: "delay")) }
        try await Task.sleep(for: .milliseconds(150))
        await #expect(throws: XVPMediaSession.Failure.busy) {
          try await session.source(for: direct)
        }
        if closing { await session.close() } else { job.cancel() }
        await #expect(throws: (any Error).self) { try await job.value }
        if !closing { _ = try await session.source(for: direct) }
      }
    }
  }
#endif
