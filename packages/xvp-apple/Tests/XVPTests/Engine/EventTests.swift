import Foundation
import Testing

@testable import XVP

/// What a player tells an application besides its status.
@MainActor @Suite final class EventTests {
  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private let player = Player.undisturbed()
  private var heard: [PlaybackEvent] = []
  private var listening: Task<Void, Never>?

  init() {
    player.isMuted = true
    let events = player.events
    listening = Task { [weak self] in
      for await event in events { self?.heard.append(event) }
    }
  }

  isolated deinit {
    listening?.cancel()
    player.close()
  }

  private func wait(_ reason: String, until isTrue: () -> Bool) async throws {
    let deadline = ContinuousClock.now + .seconds(20)
    while !isTrue() {
      if case .failed(let error) = player.status { throw error }
      guard ContinuousClock.now < deadline else {
        throw Stalled(description: "\(reason): \(player.status) at \(player.currentTime), \(heard)")
      }
      try await Task.sleep(for: .milliseconds(5))
    }
  }

  /// A stream with these lines in its lists. SERVER stands for the address of the server.
  private func stream(
    _ files: StreamMaker.Files, _ lines: @escaping @Sendable (MediaServer.Request) -> [String]
  ) async throws -> URL {
    let server = try await MediaServer(files) { request, response in
      guard request.path.hasPrefix("/v"), request.path.hasSuffix("index.m3u8") else {
        return response
      }
      var changed = response
      let host = "http://\(request.headers["host"] ?? "")"
      let added =
        (lines(request) + ["#EXT-X-PROGRAM-DATE-TIME:2026-12-24T04:00:00Z", "#EXT-X-MAP"])
        .joined(separator: "\n").replacing("SERVER", with: host)
      changed.body = Data(
        String(decoding: response.body, as: UTF8.self).replacing("#EXT-X-MAP", with: added).utf8)
      return changed
    }
    self.server = server
    return server.url.appending(path: "index.m3u8")
  }
  private var server: MediaServer?

  private var started: [String] {
    heard.compactMap { if case .dateRangeStarted(let range) = $0 { range.id } else { nil } }
  }

  @Test func aStreamSaysWhatItMarks() async throws {
    let url = try await stream(StreamMaker(duration: 8).files()) { _ in
      [
        #"#EXT-X-DATERANGE:ID="late",START-DATE="2026-12-24T04:00:06Z",DURATION=1"#,
        #"#EXT-X-DATERANGE:ID="show",CLASS="tv",START-DATE="2026-12-24T04:00:00Z",X-TITLE="One, two""#,
        #"#EXT-X-DATERANGE:ID="ad",START-DATE="2026-12-24T04:00:01Z",SCTE35-OUT=0xFC30"#,
        #"#EXT-X-DATERANGE:ID="ad",START-DATE="2026-12-24T04:00:01Z",DURATION=0.5,SCTE35-IN=0xFC31"#,
      ]
    }
    try await player.open(url, autoplay: true)
    try await wait("the ad") { started.contains("ad") }
    #expect(player.currentTime >= 1 && player.currentTime < 1.6, "\(player.currentTime)")
    #expect(started == ["show", "ad"])
    let ranges = player.dateRanges
    #expect(ranges.map(\.id) == ["show", "ad", "late"])
    #expect(ranges[0].kind == "tv" && ranges[0].attributes["X-TITLE"] == "One, two")
    #expect(ranges[0].start == 0 && ranges[0].end == nil)
    // Two lines speak of the ad, and both count.
    #expect(ranges[1].start == 1 && ranges[1].end == 1.5)
    #expect(ranges[1].attributes["SCTE35-OUT"] == "0xFC30")
    #expect(ranges[1].attributes["SCTE35-IN"] == "0xFC31")
    // Whoever goes over a beginning did not see it, but one to come counts again.
    try await player.seek(to: 0.5)
    try await wait("the ad again") { started.count == 3 }
    try await player.seek(to: 7)
    try await wait("the end") { player.status == .ended }
    #expect(started == ["show", "ad", "ad"])
    player.close()
    #expect(player.dateRanges.isEmpty)
  }

  @Test func aBreakBeginsAndEnds() async throws {
    var files = try await StreamMaker(duration: 3).files()
    for (name, data) in try await StreamMaker(duration: 1).files() { files["ad/\(name)"] = data }
    files["ads.json"] = Data(
      #"{"ASSETS": [{"URI": "ad/index.m3u8"}, {"URI": "ad/index.m3u8"}]}"#.utf8)
    let url = try await stream(files) { _ in
      [
        #"#EXT-X-DATERANGE:CLASS="com.apple.hls.interstitial",ID="one","#
          + #"START-DATE="2026-12-24T04:00:01Z",X-ASSET-LIST="SERVER/ads.json",X-RESUME-OFFSET=0"#
      ]
    }
    try await player.open(url, autoplay: true)
    try await wait("the end") { player.status == .ended }
    let breaks = heard.compactMap { event -> String? in
      switch event {
      case .interstitialStarted(let item): "\(item.id) \(item.index)/\(item.count) starts"
      case .interstitialEnded(let item, let endsBreak):
        "\(item.id) \(item.index) ends\(endsBreak ? " the break" : "")"
      default: nil
      }
    }
    #expect(breaks == ["one 0/2 starts", "one 0 ends", "one 1/2 starts", "one 1 ends the break"])
  }

  @Test func aTrackChanges() async throws {
    let words = "1\n00:00:00,000 --> 00:00:09,000\nHello\n\n"
    let sizes = [CGSize(width: 160, height: 90), CGSize(width: 320, height: 180)]
    let url = try await stream(StreamMaker(duration: 4, sizes: sizes).files()) { _ in [] }
    try await player.open(url)
    func last(_ kind: MediaTrack.Kind) -> MediaTrack?? {
      heard.compactMap { event -> MediaTrack?? in
        if case .trackChanged(let track, let of) = event, of == kind { .some(track) } else { nil }
      }.last
    }
    try await wait("the first tracks") { last(.video) != nil && last(.audio) != nil }
    #expect(last(.video) == player.currentVideoTrack && last(.audio) == player.selectedAudioTrack)
    #expect(last(.subtitles) == nil)
    let other = try #require(player.videoTracks.first { $0 != player.currentVideoTrack })
    player.selectedVideoTrack = other
    player.play()
    try await wait("the other quality") { last(.video) == .some(other) }
    let track = try await player.addSubtitles(Data(words.utf8), label: "Mine")
    player.selectedSubtitleTrack = track
    try await wait("the subtitles") { last(.subtitles) == .some(track) }
    player.selectedSubtitleTrack = nil
    try await wait("no subtitles") { last(.subtitles) == .some(nil) }
  }

  @Test func aQueueSaysWhatPlays() async throws {
    let files = try await StreamMaker(duration: 1).files()
    let url = try await stream(files) { _ in [] }
    let queue = PlaybackQueue([.init(url), .init(url)], player: player)
    let ids = queue.items.map(\.id)
    #expect(try await queue.next())
    try await wait("the end") { queue.currentIndex == 1 && player.status == .ended }
    queue.items.removeLast()
    var items: [PlaybackQueue.Item.ID?] {
      heard.compactMap { if case .itemChanged(let id) = $0 { .some(id) } else { nil } }
    }
    try await wait("the last word") { items.count == 3 }
    #expect(items == [ids[0], ids[1], nil])
  }
}
