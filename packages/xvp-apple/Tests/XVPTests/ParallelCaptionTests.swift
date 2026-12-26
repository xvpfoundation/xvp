import SwiftUI
import Testing

@testable import XVP

extension CodecTests {
  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func dualSubtitles(_ path: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: path)
    try await player.setSubtitles(Data("WEBVTT\n\n00:00.000 --> 00:02.000\nNight Signal".utf8))
    try await player.seek(to: 0.75)
    try await wait(player) { player.caption == "Night Signal" }
    let id = player.connection
    let extra = Data("1\n00:00:00,500 --> 00:00:01,500\nمرحبا\n".utf8)
    try await player.setSecondarySubtitles(extra)
    #expect(player.secondaryCues.map(\.text) == ["مرحبا"])
    #expect(player.accessibleCaptions == "Night Signal\nمرحبا")
    #expect(player.connection == id && player.state == .paused)
    let both = try sampleCaptionLayers(player)
    print(
      "XVP DUAL software=\(player.usesSoftwareDecoding) top=\(both.top) bottom=\(both.bottom)")
    #expect(both.top > 40)
    if path == .native {
      #expect(both.bottom > 40)
    } else {
      #expect(both.bottom == 0)
      try await wait(player) { player.progress.compositedFrames > 0 }
    }
    player.secondarySubtitleDelay = 0.5
    #expect(player.secondaryCues.isEmpty && player.caption == "Night Signal")
    let hidden = try sampleCaptionLayers(player)
    #expect(hidden.top == 0 && hidden.bottom == both.bottom)
    player.secondarySubtitleDelay = 61
    #expect(player.secondarySubtitleDelay == 0.5)
    player.secondarySubtitleDelay = 0
    await #expect(throws: XVPError.self) { try await player.setSecondarySubtitles(Data([0xff])) }
    #expect(player.secondaryCues.first?.text == "مرحبا")
    let task = Task { try await player.setSecondarySubtitles(nil) }
    task.cancel()
    await #expect(throws: CancellationError.self) { try await task.value }
    #expect(player.secondaryCues.first?.text == "مرحبا")
    try await player.seek(to: 1.75)
    try await wait(player) { player.secondaryCues.isEmpty && player.caption == "Night Signal" }
    try await player.seek(to: 0.75)
    try await wait(player) { player.secondaryCues.first?.text == "مرحبا" }
    try await player.setSubtitles(nil)
    try await wait(player) { player.caption == nil && player.accessibleCaptions == "مرحبا" }
    try await player.setSecondarySubtitles(nil)
    #expect(player.secondaryCues.isEmpty && player.accessibleCaptions == nil)
    try await player.setSecondarySubtitles(extra)
    player.secondarySubtitleDelay = -0.1
    try await player.open(clip, decoding: path)
    try await player.seek(to: 0.75)
    #expect(player.secondaryCues.isEmpty && player.secondarySubtitleDelay == 0)
  }

  @Test func translatedEmbeddedTrack() async throws {
    let file = try #require(Bundle.module.url(forResource: "Tracks", withExtension: "mkv"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(file, decoding: .software)
    let embedded = try #require(player.media?.tracks.first { $0.kind == .subtitle })
    try await player.select(.subtitle, id: embedded.id)
    let text = Data("WEBVTT\n\n00:02.000 --> 00:03.000\nこんにちは".utf8)
    try await player.setSecondarySubtitles(text)
    try await player.seek(to: 2.5)
    try await wait(player) {
      player.accessibleCaptions == "Second line\nこんにちは" && player.progress.compositedFrames > 0
    }
    let pixels = try sampleCaptionLayers(player)
    #expect(pixels.top > 40 && pixels.bottom == 0)
    player.play()
    try await wait(player) { player.currentTime > 3.1 && player.secondaryCues.isEmpty }
    player.pause()
    try await player.seek(to: 2.5)
    try await wait(player) { player.accessibleCaptions == "Second line\nこんにちは" }
    try await player.select(.subtitle, id: nil)
    try await wait(player) { player.caption == nil && player.accessibleCaptions == "こんにちは" }
  }

  private func sampleCaptionLayers(_ player: XVPPlayer) throws -> (top: Int, bottom: Int) {
    let layers = CaptionLayers(player: player, style: CaptionAppearance(), showsControls: false)
      .frame(width: 640, height: 360).background(Color.gray)
    let renderer = ImageRenderer(content: layers)
    renderer.scale = 1
    let image = try #require(renderer.cgImage)
    let ctx = try #require(
      CGContext(
        data: nil, width: 640, height: 360, bitsPerComponent: 8, bytesPerRow: 2560,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    ctx.draw(image, in: CGRect(x: 0, y: 0, width: 640, height: 360))
    let pixels = try #require(ctx.data).assumingMemoryBound(to: UInt8.self)
    func count(_ rows: Range<Int>) -> Int {
      var n = 0
      for row in rows {
        for x in 0..<640 {
          if pixels[2560 * row + x * 4] > 200 { n += 1 }
        }
      }
      return n
    }
    return (count(0..<120), count(240..<360))
  }
}
