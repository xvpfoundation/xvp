import Foundation
import Testing

@testable import XVP

extension PlayerSoundTests {
  /// One second is just under 42 frames of 24 ms at 32 kbit/s.
  private static func station(names: Bool) -> Data {
    let frame = Data([0xff, 0xfb, 0x14, 0xc4]) + Data(count: 92)
    var data = Data()
    for part in 0..<12 {
      for _ in 0..<42 { data.append(frame) }
      if names {
        let title = part < 2 ? "First" : "Second"
        let note = Data("StreamTitle='\(title)';".utf8)
        data.append(2)
        data.append(note)
        data.append(Data(count: 32 - note.count))
      }
    }
    return data
  }

  @Test(arguments: [true, false]) func radioShowsTheSongWhenItPlays(names: Bool) async throws {
    let bytes = Self.station(names: names)
    let server = try await MediaServer { _ in
      var headers = ["Content-Type": "audio/mpeg"]
      if names {
        headers["icy-name"] = "Radio"
        headers["icy-metaint"] = String(42 * 96)
      }
      return .init(headers: headers, body: bytes, speed: 16_000)
    }
    let player = Player.undisturbed()
    player.isMuted = true
    defer { player.close() }
    try await player.open(server.url.appending(path: "live.mp3"), autoplay: true)
    #expect(server.requests.contains { $0.headers["icy-metadata"] == "1" })
    #expect(player.activeRoute == .engine)
    try await wait(player, "first song") { player.currentTime > 1.5 }
    #expect(player.info.title == (names ? "First" : nil))
    try await wait(player, "second song") { player.currentTime > 3.5 }
    #expect(player.info.title == (names ? "Second" : nil))
    #expect(player.info.tags["artist"] == (names ? "Radio" : nil))
  }
}
