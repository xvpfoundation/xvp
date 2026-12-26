import Foundation
import Testing

@testable import XVP

/// Breaks in a stream, played from a server through the decoders of the system.
@MainActor @Suite(.serialized) struct InterstitialTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private func wait(
    _ player: Player, _ reason: String, seconds: Double = 15, until isTrue: () -> Bool
  ) async throws {
    let deadline = ContinuousClock.now + .seconds(seconds)
    while !isTrue() {
      if case .failed(let error) = player.status { throw error }
      guard ContinuousClock.now < deadline else {
        throw Stalled(description: "\(reason): \(player.status) at \(player.currentTime)")
      }
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  /// A film with date ranges, and an ad next to it.
  private func server(
    film: Double = 8, ad: Double = 2, list: String? = nil, _ ranges: String...
  ) async throws -> MediaServer {
    var files = try await StreamMaker(duration: film).files()
    for (name, data) in try await StreamMaker(duration: ad).files() { files["ad/\(name)"] = data }
    files["ads.json"] = list.map { Data($0.utf8) }
    let all = files
    let server = try await MediaServer { request in
      let path = String(request.path.dropFirst().prefix { $0 != "?" })
      guard var data = all[path] else { return .status(404) }
      if path.hasPrefix("v"), path.hasSuffix("index.m3u8") {
        // The addresses in a date range are absolute.
        let host = "http://\(request.headers["host"] ?? "")"
        let lines = ranges.map {
          "#EXT-X-DATERANGE:CLASS=\"com.apple.hls.interstitial\","
            + $0.replacing("SERVER", with: host) + "\n"
        }
        let list = String(decoding: data, as: UTF8.self).replacing(
          "#EXT-X-MAP",
          with: "\(lines.joined())#EXT-X-PROGRAM-DATE-TIME:2026-12-24T04:00:00Z\n#EXT-X-MAP")
        data = Data(list.utf8)
      }
      let type = path.hasSuffix("m3u8") ? "application/vnd.apple.mpegurl" : "video/mp4"
      return .file(data, for: request, type: type)
    }
    return server
  }

  private func range(_ id: String, at second: Int, _ rest: String) -> String {
    "ID=\"\(id)\",START-DATE=\"2026-12-24T04:00:0\(second)Z\",\(rest)"
  }

  private func player(
    _ server: MediaServer, _ change: (inout PlaybackOptions) -> Void = { _ in }
  ) async throws -> Player {
    let player = Player.undisturbed()
    player.isMuted = true
    var options = PlaybackOptions()
    options.route = .engine
    change(&options)
    try await player.open(
      server.url.appending(path: "index.m3u8"), options: options, autoplay: true)
    return player
  }

  @Test func aBreakPlaysOverTheStreamAndTheStreamGoesOn() async throws {
    let server = try await server(
      range("one", at: 3, "X-ASSET-URI=\"SERVER/ad/index.m3u8\",X-RESUME-OFFSET=0"))
    let player = try await player(server)
    defer { player.close() }
    #expect(player.interstitial == nil && player.overlay == nil)
    try await wait(player, "the break") { player.interstitial != nil }
    let item = try #require(player.interstitial)
    #expect(item.id == "one" && item.index == 0 && item.count == 1)
    #expect(item.isSkippable && !item.offersSkip)
    #expect(abs((item.duration ?? 0) - 2) < 0.2)
    // The stream stands still where the break is, and the controls show the ad.
    #expect(abs(player.currentTime - 3) < 0.08, "\(player.currentTime)")
    let overlay = try #require(player.overlay?.surface)
    #expect(overlay.layer !== player.surface?.layer)
    try await wait(player, "the ad moves") { item.clock.time > 0.3 }
    #expect(player.status == .playing && player.isPlaying)
    player.pause()
    try await wait(player, "the ad pauses") { player.status == .paused }
    let stopped = item.clock.time
    try await Task.sleep(for: .milliseconds(400))
    #expect(player.interstitial != nil && abs(item.clock.time - stopped) < 0.1)
    #expect(abs(player.currentTime - 3) < 0.08)
    // A key that skips some seconds does not leave the break, and there is no picture to
    // step to.
    player.skip(by: 10)
    #expect(try await player.step(.forward) == nil)
    player.play()
    try await wait(player, "the stream goes on") { player.interstitial == nil }
    try await wait(player, "its own picture") { player.overlay == nil }
    #expect(abs(player.currentTime - 3) < 0.4, "\(player.currentTime)")
    try await wait(player, "the end") { player.status == .ended }
    #expect(await player.statistics().stalls == 0)
  }

  @Test func aViewerSkipsAnAdWhenTheServiceAllowsIt() async throws {
    let list = """
      {"ASSETS": [{"URI": "missing.m3u8"}, {"URI": "ad/index.m3u8"}, {"URI": "ad/index.m3u8"}],
       "SKIP-CONTROL": {"OFFSET": 1}}
      """
    let server = try await server(
      ad: 4, list: list, range("one", at: 2, "X-ASSET-LIST=\"SERVER/ads.json\""))
    let player = try await player(server)
    defer { player.close() }
    try await wait(player, "the break") { player.interstitial != nil }
    let first = try #require(player.interstitial)
    #expect(first.index == 1 && first.count == 3 && !first.isSkippable)
    player.skipInterstitial()
    try await wait(player, "the button") { player.interstitial?.offersSkip == true }
    let seen = first.clock.time
    #expect(seen > 0.9 && seen < 1.4, "\(seen)")
    player.skipInterstitial()
    try await wait(player, "the stream") { player.interstitial == nil }
    // Without another rule the break took the place of as much of the stream.
    try await wait(player, "its own picture") { player.overlay == nil }
    #expect(abs(player.currentTime - 2 - seen) < 0.6, "\(player.currentTime)")
  }

  @Test func breaksCanSurroundAStream() async throws {
    let server = try await server(
      film: 3,
      range("first", at: 0, "CUE=\"PRE\",X-ASSET-URI=\"SERVER/ad/index.m3u8\""),
      range("last", at: 3, "CUE=\"POST\",X-ASSET-URI=\"SERVER/ad/index.m3u8\""))
    let player = try await player(server)
    defer { player.close() }
    try await wait(player, "the first break") { player.interstitial?.id == "first" }
    #expect(player.currentTime < 0.05)
    try await wait(player, "the stream") { player.interstitial == nil }
    try await wait(player, "the last break") { player.interstitial?.id == "last" }
    #expect(player.isPlaying)
    try await wait(player, "the end") { player.status == .ended }
    #expect(player.interstitial == nil && !player.isPlaying)
  }

  @Test func anAdThatFailsIsNoTroubleForTheStream() async throws {
    let server = try await server(
      film: 4, range("one", at: 1, "X-ASSET-URI=\"SERVER/missing.m3u8\",X-RESUME-OFFSET=3"))
    let player = try await player(server)
    defer { player.close() }
    try await wait(player, "the end") {
      #expect(player.interstitial == nil)
      return player.status == .ended
    }
    #expect(await player.statistics().stalls == 0)
  }

  @Test func anApplicationCanLeaveBreaksOut() async throws {
    let server = try await server(
      film: 3, range("one", at: 1, "X-ASSET-URI=\"SERVER/ad/index.m3u8\""))
    let player = try await player(server) { $0.playsInterstitials = false }
    defer { player.close() }
    try await wait(player, "the end") { player.status == .ended }
    #expect(!server.requests.contains { $0.path.contains("/ad/") })
  }

  // An Apple TV shows only what AVPlayer plays in a small window.
  #if !os(tvOS)
    /// The next item is ready only in the last ten seconds.
    @Test(.enabled { await PictureInPicture.isSupported }, arguments: [4.0, 14])
    func theSmallWindowGoesOnWithTheQueue(film: Double) async throws {
      let server = try await server(
        film: film, range("one", at: 1, "X-ASSET-URI=\"SERVER/ad/index.m3u8\""))
      let player = Player.undisturbed()
      player.isMuted = true
      defer { player.close() }
      let next = try await MediaServer(await StreamMaker(duration: 2).files())
      let queue = PlaybackQueue(
        [server, next].map { .init($0.url.appending(path: "index.m3u8")) }, player: player)
      #expect(try await queue.next())
      // As a view does it.
      player.pictureInPicture.attach(player.surface)
      try await wait(player, "the ad") { (player.interstitial?.clock.time ?? 0) > 0.3 }
      #expect(player.pictureInPicture.layer === player.overlay?.surface?.layer)
      #expect(try await queue.next())
      #expect(player.overlay == nil)
      #expect(player.pictureInPicture.layer === player.surface?.layer)
    }
  #endif

  @Test func whatSignsInToAServerStaysThere() async throws {
    let ads = try await MediaServer(await StreamMaker(duration: 2).files())
    let server = try await server(
      film: 4, range("one", at: 1, "X-ASSET-URI=\"\(ads.url.absoluteString)/index.m3u8\""))
    let player = Player.undisturbed()
    player.isMuted = true
    defer { player.close() }
    let source = MediaSource(
      server.url.appending(path: "index.m3u8"), headers: ["Authorization": "secret"])
    try await player.open(source, autoplay: true)
    try await wait(player, "the break") { player.interstitial != nil }
    #expect(server.requests.allSatisfy { $0.headers["authorization"] == "secret" })
    #expect(!ads.requests.isEmpty)
    #expect(ads.requests.allSatisfy { $0.headers["authorization"] == nil })
  }
}
