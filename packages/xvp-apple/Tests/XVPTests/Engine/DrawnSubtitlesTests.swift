import CoreGraphics
import Foundation
import Testing

@testable import XVP

/// Subtitles that are pictures. The engine draws them on the film.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct DrawnSubtitlesTests {
  private func open(_ name: String, on route: PlaybackRoute? = nil) async throws -> Player {
    let file = try #require(Bundle.module.url(forResource: name, withExtension: "mkv"))
    let player = Player.undisturbed()
    player.isMuted = true
    var options = PlaybackOptions()
    options.subtitleLanguages = []
    options.route = route
    try await player.open(file, options: options)
    return player
  }

  /// How bright each pixel is.
  private func light(_ image: CGImage) throws -> [UInt8] {
    let (width, height) = (image.width, image.height)
    let context = CGContext(
      data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width,
      space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
    context?.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    let pixels = try #require(context?.data?.assumingMemoryBound(to: UInt8.self))
    return Array(UnsafeBufferPointer(start: pixels, count: width * height))
  }

  /// How many pixels are not alike.
  private func distance(_ one: [UInt8], _ other: [UInt8]) -> Int {
    guard one.count == other.count else { return .max }
    return zip(one, other).count { abs(Int($0) - Int($1)) > 40 }
  }

  /// The picture on the screen, once it is as it should be.
  private func picture(
    of player: Player, _ what: String, where isRight: ([UInt8]) -> Bool = { _ in true }
  ) async throws -> [UInt8] {
    let deadline = ContinuousClock.now + .seconds(10)
    while ContinuousClock.now < deadline {
      if let image = await player.snapshot() {
        let light = try light(image)
        if isRight(light) { return light }
      }
      try await Task.sleep(for: .milliseconds(10))
    }
    throw PlaybackError(.unsupported, "no picture \(what)")
  }

  @Test(arguments: ["sup", "dvdsub", "dvbsub"])
  func theyArePartOfThePicture(name: String) async throws {
    let player = try await open(name)
    defer { player.close() }
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    // The theater draws only now and then.
    try await Task.sleep(for: .milliseconds(200))
    let plain = try await picture(of: player, "without them")
    let track = try #require(player.subtitleTracks.first)
    #expect(player.selectedSubtitleTrack == nil)

    player.selectedSubtitleTrack = track
    let drawn = try await picture(of: player, "with them") { distance($0, plain) > 20 }
    #expect(player.selectedSubtitleTrack == track && player.activeRoute == .engine)
    #expect(player.status == .paused && player.currentTime == 1)
    // They are not there a second time, as a text.
    #expect(player.cues.isEmpty)

    let reader = try await open(name, on: .reader)
    defer { reader.close() }
    let other = try Theater(reader)
    defer { other.close() }
    try await reader.seek(to: 1)
    try await Task.sleep(for: .milliseconds(200))
    let without = try await picture(of: reader, "without them in the reader")
    reader.selectedSubtitleTrack = reader.subtitleTracks.first
    // The film itself is a little darker in the reader, so take that from there.
    let expected = plain.indices.map { index in
      let isDrawn = abs(Int(drawn[index]) - Int(plain[index])) > 8
      return isDrawn ? drawn[index] : without[index]
    }
    _ = try await picture(of: reader, "like that of the reader") { distance($0, expected) < 20 }

    player.selectedSubtitleTrack = nil
    _ = try await picture(of: player, "without them again") { distance($0, plain) == 0 }
  }

  @Test func theFilmGoesOnWhenTheyCome() async throws {
    let player = try await open("sup")
    defer { player.close() }
    let theater = try Theater(player)
    defer { theater.close() }
    let plain = try await picture(of: player, "without them")
    player.play()
    while player.currentTime < 0.5 { try await Task.sleep(for: .milliseconds(10)) }
    player.selectedSubtitleTrack = player.subtitleTracks.first
    _ = try await picture(of: player, "with them") { distance($0, plain) > 20 }
    #expect(player.status == .playing && player.activeRoute == .engine)
    #expect(await player.statistics().stalls == 0)
    while player.status != .ended { try await Task.sleep(for: .milliseconds(10)) }
  }
}
