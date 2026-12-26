#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import Testing

  @testable import XVP

  import AVFoundation
  #if os(macOS)
    import AppKit
  #endif

  private let eventPort = ProcessInfo.processInfo.environment["XVP_EVENTS_PORT"].flatMap(
    UInt16.init)
  private func eventManifest() throws -> URL {
    let port = try #require(eventPort)
    return try #require(URL(string: "http://127.0.0.1:\(port)/repeat.mpd"))
  }

  extension CodecTests {
    @Test(.enabled(if: eventPort != nil))
    func nativeTimedTitles() async throws {
      let port = try #require(eventPort)
      let url = try #require(URL(string: "http://127.0.0.1:\(port)/native.m3u8"))
      let player = XVPPlayer()
      player.isMuted = true
      #if os(macOS)
        _ = NSApplication.shared
        let layer = AVPlayerLayer(player: player.output)
        let window = try panel(layer, on: #require(NSScreen.screens.first))
        defer { window.close() }
      #endif
      defer { player.close() }
      var titles: [String] = []
      var starts: [Double] = []
      player.onNativeTitle = { [weak player] title, interval in
        titles.append(title)
        starts.append(interval.lowerBound)
        #expect(abs(interval.upperBound - interval.lowerBound - 0.5) < 0.001)
        #expect(interval.contains(player?.output.currentTime().seconds ?? -1))
      }
      try await player.open(url, autoplay: true, decoding: .native)
      let item = try #require(player.output.currentItem)
      try await wait(player, timeout: .seconds(8)) { player.currentTime >= 2.85 }
      print("XVP TIT2 first=\(starts) count=\(titles.count)")
      try #require(titles == ["صوت", "Two"])
      #expect(abs(starts[0] - 0.167) < 0.002 && abs(starts[1] - 2.167) < 0.002)
      try await player.seek(to: 3.75)
      try await wait(player) { player.currentTime >= 4.85 }
      try #require(titles == ["صوت", "Two", "Trois"])
      try await player.seek(to: 1.5)
      try await wait(player) { player.currentTime >= 2.85 }
      try #require(titles == ["صوت", "Two", "Trois", "Two"])
      #expect(player.output.currentItem === item && player.reconnectAttempts == 0)
      let report = try #require(player.playbackReport())
      #expect(!report.contains("صوت") && !report.contains("Trois"))
      player.onNativeTitle = nil
      #expect(!item.outputs.contains { $0 is AVPlayerItemMetadataOutput })
      try await wait(player) { player.currentTime >= 4.85 }
      #expect(titles.count == 4)
      player.onNativeTitle = { _, _ in Issue.record("Unexpected late title") }
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(clip, autoplay: true, decoding: .software)
      #expect(!item.outputs.contains { $0 is AVPlayerItemMetadataOutput })
      try await wait(player) { player.progress.videoFrames >= 3 && player.currentTime > 0.25 }
      player.onNativeTitle = nil
      try await player.open(url, decoding: .native)
      let next = try #require(player.output.currentItem)
      #expect(!next.outputs.contains { $0 is AVPlayerItemMetadataOutput })
      player.onNativeTitle = { _, _ in Issue.record("Title after shutdown") }
      #expect(next.outputs.contains { $0 is AVPlayerItemMetadataOutput })
      try await player.shutdown(timeout: .seconds(2))
      #expect(!next.outputs.contains { $0 is AVPlayerItemMetadataOutput })
    }

    @Test(.enabled(if: eventPort != nil))
    func dashEventWindow() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.dashEvents = true
      try await player.open(eventManifest(), decoding: .software, options: options)
      try await wait(player) { player.timedEvents.count >= 2 }
      #expect(player.state == .paused && player.currentTime == 0)
      #expect(player.timedEvents(in: 0..<0.25).isEmpty)
      let title = try #require(player.timedEvents(in: 0.25..<0.75).first)
      #expect(title.title == "صوت" && title.duration == 0.5)
      #expect(title.id == 7 && title.scheme == "https://aomedia.org/emsg/ID3")
      #expect(title.value == "live" && title.data.starts(with: Data("ID3".utf8)))
      player.play()
      try await wait(player, timeout: .seconds(18)) { player.state == .ended }
      let messages = player.timedEvents
      print(
        "XVP EVENTS \(messages.map(\.start)) frames=\(player.progress.videoFrames) audio=\(player.progress.audioBuffers)"
      )
      #expect(messages.map(\.start) == [0.25, 0.75, 2.5, 6.25, 6.75, 8.5])
      #expect(messages.compactMap(\.title) == ["صوت", "صوت"])
      #expect(player.timedEvents(in: 6.75..<8.5).map(\.data) == [Data([1, 0, 2])])
      #expect(messages.last?.data == Data([8, 3]))
      #expect(player.progress.videoFrames == 288 && player.progress.audioBuffers > 550)
      #expect(player.reconnectAttempts == 0)
      let report = try #require(player.playbackReport())
      #expect(!report.contains("صوت") && !report.contains("urn:example"))
      player.close()
      #expect(player.timedEvents.isEmpty)
    }

    @Test(.enabled(if: eventPort != nil))
    func dashEventSeek() async throws {
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.dashEvents = true
      let url = try eventManifest()
      try await player.open(url, decoding: .software, options: options)
      try await wait(player) { !player.timedEvents.isEmpty }
      try await player.seek(to: 6.1)
      try await wait(player) { player.timedEvents.contains { $0.start == 6.25 } }
      #expect(player.timedEvents.allSatisfy { $0.start >= 6 })
      try await player.seek(to: 0)
      try await wait(player) { player.timedEvents.contains { $0.start == 0.25 } }
      #expect(player.timedEvents.allSatisfy { $0.start < 6 })
      #expect(player.state == .paused)
      try await player.open(url, autoplay: true, decoding: .software)
      try await wait(player) { player.currentTime > 0.8 && player.progress.videoFrames > 10 }
      #expect(player.timedEvents.isEmpty)
    }
  }
#endif
