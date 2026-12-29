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

  /// A white 32 by 6 rectangle on the 128 by 72 film.
  private var sidecar: Data {
    func segment(_ kind: UInt8, _ body: [UInt8]) -> [UInt8] {
      [80, 71, 0, 0, 0, 0, 0, 0, 0, 0, kind, 0, UInt8(body.count)] + body
    }
    var data = Data(segment(22, [0, 128, 0, 72, 16, 0, 0, 128, 0, 0, 1, 0, 0, 0, 0, 0, 48, 0, 55]))
    data += segment(20, [0, 0, 1, 235, 128, 128, 255])
    let rows = Array(repeating: [UInt8](arrayLiteral: 0, 160, 1, 0, 0), count: 6).flatMap { $0 }
    data += segment(21, [0, 0, 0, 192, 0, 0, 34, 0, 32, 0, 6] + rows)
    return data + segment(128, [])
  }

  @Test(arguments: [PlaybackRoute.engine, .reader])
  func twoPictureFilesKeepTheirOwnDelay(route: PlaybackRoute) async throws {
    let player = try await open("sup", on: route)
    defer { player.close() }
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    try await Task.sleep(for: .milliseconds(200))
    let plain = try await picture(of: player, "before the files")
    player.selectedSubtitleTrack = try await player.addSubtitles(sidecar, label: "One")
    let first = try await picture(of: player, "with one sign") { distance($0, plain) > 20 }
    let other = try await player.addSubtitles(sidecar, label: "Two")
    try #require(player.availableSecondarySubtitles.contains(other))
    player.secondarySubtitleTrack = other
    let both = try await picture(of: player, "with both signs") { distance($0, first) > 20 }
    #expect(distance(both, plain) > distance(first, plain))
    player.secondarySubtitleDelay = 2
    _ = try await picture(of: player, "before the second sign") { distance($0, first) == 0 }
    player.secondarySubtitleDelay = 0
    _ = try await picture(of: player, "both visible again") { distance($0, both) == 0 }
    player.secondarySubtitleTrack = nil
    _ = try await picture(of: player, "after removing the second sign") { distance($0, first) == 0 }
  }

  @Test(arguments: [PlaybackRoute.engine, .reader])
  func aPausedPictureHasTheLastDelayHoweverFastItChanges(route: PlaybackRoute) async throws {
    let player = try await open("sup", on: route)
    defer { player.close() }
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    try await Task.sleep(for: .milliseconds(200))
    let plain = try await picture(of: player, "before the sidecar")
    player.selectedSubtitleTrack = try await player.addSubtitles(sidecar, label: "Pictures")
    _ = try await picture(of: player, "with the sidecar") { distance($0, plain) > 20 }
    // The second change comes while the first one still brings its picture.
    for pause in stride(from: 0, through: 45, by: 3) {
      player.subtitleDelay = 0
      try await Task.sleep(for: .milliseconds(pause))
      player.subtitleDelay = 2
      _ = try await picture(of: player, "with the last delay after \(pause) ms") {
        distance($0, plain) == 0
      }
    }
  }

  @Test(arguments: [PlaybackRoute.engine, .reader])
  func aBluRaySidecarFollowsThePicture(route: PlaybackRoute) async throws {
    let player = try await open("sup", on: route)
    defer { player.close() }
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    try await Task.sleep(for: .milliseconds(200))
    let plain = try await picture(of: player, "before the sidecar")
    let track = try await player.addSubtitles(sidecar, label: "Pictures")
    #expect(track.codec == "hdmv_pgs_subtitle")
    player.selectedSubtitleTrack = track
    _ = try await picture(of: player, "with the sidecar") { distance($0, plain) > 20 }
    #expect(player.searchableCues.isEmpty && player.cues.isEmpty)
    player.subtitleDelay = 2
    _ = try await picture(of: player, "before the delayed sidecar") { distance($0, plain) == 0 }
    player.subtitleDelay = 0
    _ = try await picture(of: player, "after resetting the delay") { distance($0, plain) > 20 }
    player.selectedSubtitleTrack = nil
    _ = try await picture(of: player, "after removing the sidecar") { distance($0, plain) == 0 }
  }

  @Test func anIMSCImageFollowsThePictureAndDelay() async throws {
    let xml = """
      <tt xmlns="http://www.w3.org/ns/ttml" xmlns:s="http://www.w3.org/ns/ttml#styling"
        s:extent="4px 4px"><head><layout>
        <region xml:id="r" s:origin="1px 2px" s:extent="1px 1px"/>
        </layout></head><body><div region="r" begin="0.5s" end="2s">
        <image type="image/png" s:extent="1px 1px"
          src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z8DwHwAFAAH/iZk9HQAAAABJRU5ErkJggg=="/>
        </div></body></tt>
      """
    let player = try await open("sup", on: .engine)
    defer { player.close() }
    let track = try await player.addSubtitles(Data(xml.utf8), label: "IMSC")
    #expect(track.codec == "ttml")
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    try await Task.sleep(for: .milliseconds(200))
    let plain = try await picture(of: player, "before the PNG")
    player.selectedSubtitleTrack = track
    _ = try await picture(of: player, "with the PNG") { distance($0, plain) > 20 }
    #expect(player.searchableCues.isEmpty && player.cues.isEmpty)
    player.subtitleDelay = 2
    _ = try await picture(of: player, "before the delayed PNG") { distance($0, plain) == 0 }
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
