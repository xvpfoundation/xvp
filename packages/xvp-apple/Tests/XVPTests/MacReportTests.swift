#if DEBUG && (os(macOS) || (os(tvOS) && targetEnvironment(simulator)))
  import AVFoundation
  import Testing
  import XVP

  // Check every field, including event payloads, against the public v1 schema.
  struct ExportCheck {
    let events: [(Int, String)]
    let seeks: Int
    let stalls: Int
    let duration: Int
    let discarded: Int

    @MainActor init(_ player: XVPPlayer) throws {
      let text = try #require(player.playbackReport())
      let data = Data(text.utf8)
      try #require(data.count < 8192 && !text.contains("XVP-private"))
      let fields = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
      let names = [
        "open", "ready", "play", "playing", "paused", "seek", "switch", "buffering", "reconnecting",
        "ended", "error",
      ]
      try #require(
        Set(fields.keys)
          == Set([
            "version", "readyMs", "startupMs", "seeks", "stalls", "stalledMs", "discarded",
            "events",
          ]))
      func number(_ value: Any?) throws -> Int {
        let n = try #require(value as? NSNumber)
        try #require(CFGetTypeID(n) != CFBooleanGetTypeID())
        let result = try #require(n as? Int)
        try #require(result >= 0)
        return result
      }
      try #require(try number(fields["version"]) == 1)
      for key in ["readyMs", "startupMs"] where !(fields[key] is NSNull) {
        _ = try number(fields[key])
      }
      seeks = try number(fields["seeks"])
      stalls = try number(fields["stalls"])
      duration = try number(fields["stalledMs"])
      discarded = try number(fields["discarded"])
      let rows = try #require(fields["events"] as? [[Any]])
      try #require((1...128).contains(rows.count))
      var previous = 0
      events = try rows.map { row in
        try #require(row.count == 2)
        let time = try number(row[0])
        let kind = try #require(row[1] as? String)
        try #require(names.contains(kind) && time >= previous)
        previous = time
        return (time, kind)
      }
    }
  }

  private let tagged = ProcessInfo.processInfo.environment["XVP_PRIVATE_MOVIE"]

  extension CodecTests {
    @Test(.enabled(if: tagged != nil), arguments: [XVPPlayer.Decoding.native, .software])
    func hostileReport(_ path: XVPPlayer.Decoding) async throws {
      let file = URL(filePath: try #require(tagged))
      let asset = AVURLAsset(url: file)
      let metadata = try await asset.load(.commonMetadata)
      let item = try #require(metadata.first { $0.commonKey == .commonKeyTitle })
      let title = try #require(try await item.load(.stringValue))
      try #require(
        title.contains("XVP-private") && title.contains("العربية")
          && title.contains("\"seeks\":999"))
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      if path == .software { options.headers = ["Authorization": "Bearer XVP-private-token"] }
      try await player.open(file, decoding: path, options: options)
      try await player.setSubtitles(
        Data("WEBVTT\n\n00:00.000 --> 00:03.900\nXVP-private caption العربية\n".utf8))
      player.play()
      try await wait(player) { player.state == .playing && player.currentTime > 0.2 }
      #expect(player.usesSoftwareDecoding == (path == .software))
      player.pause()
      let initial = try ExportCheck(player)
      #expect(initial.seeks == 0 && initial.stalls == 0)
      for i in 1...144 {
        try await player.seek(to: Double(i % 12) / 4)
        let check = try ExportCheck(player)
        try #require(check.seeks == i && check.stalls == 0)
        #expect(check.events.last?.1 == "seek")
      }
      let final = try ExportCheck(player)
      #expect(final.events.count == 128 && final.discarded >= 16)
      print(
        "XVP REPORT reader=\(player.usesSoftwareDecoding) seeks=\(final.seeks) discarded=\(final.discarded)"
      )
      let original = try #require(player.playbackReport())
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      try await player.open(clip, decoding: path)
      let clean = try ExportCheck(player)
      #expect(clean.seeks == 0 && clean.discarded == 0 && clean.events.first?.1 == "open")
      #expect(original != player.playbackReport())
      try await player.shutdown()
      #expect(player.playbackReport() == nil)
    }
  }
#endif
