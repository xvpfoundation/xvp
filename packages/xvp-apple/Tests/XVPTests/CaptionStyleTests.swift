import SwiftUI
import Testing

@testable import XVP

extension CodecTests {
  @Test func rubyKeepsTheAuthorsBrackets() async throws {
    let url = try #require(Bundle.module.url(forResource: "Readings", withExtension: "ttml"))
    let cues = try await XVPCue.parse(Data(contentsOf: url))
    #expect(cues.map(\.text) == ["🌅日【ひ】月(つき)"])
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func timedSubtitlesAcrossSeeks(_ path: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let timed = try #require(Bundle.module.url(forResource: "Timed", withExtension: "ttml"))
    let comments = try #require(Bundle.module.url(forResource: "Comments", withExtension: "vtt"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: path)
    try await player.setSubtitles(Data(contentsOf: timed))
    #expect(player.caption == "Seen")
    try await player.seek(to: 1.5)
    try await wait(player) { player.activeCues.isEmpty }
    try await player.seek(to: 2.5)
    try await wait(player) { player.caption == "Seen" }
    try await player.setSubtitles(Data(contentsOf: comments))
    try await player.seek(to: 1.5)
    try await wait(player) { player.caption == "Two" }
    try await player.seek(to: 0.5)
    try await wait(player) { player.caption == "One" }
  }

  @Test func aViewersColorTakesPrecedenceOverTheSpeakersColor() async throws {
    let source = Data("WEBVTT\n\n00:01.000 --> 00:02.000\n<c.yellow>🌅</c>Sea\n".utf8)
    let cues = try await XVPCue.parse(source)
    let cue = try #require(cues.first)
    let styled = cue.styledText(using: .white)
    #expect(styled.runs.first?.foregroundColor == Color(red: 1, green: 1, blue: 0))
    #expect(styled.runs.last?.foregroundColor == nil)
    #expect(cue.styledText(using: .red).runs.first?.foregroundColor == nil)
  }

  @Test func captionStyleChangesOverlayPixels() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: .native)
    try await player.setSubtitles(Data("WEBVTT\n\n00:00.000 --> 00:01.000\nNight Signal".utf8))
    try #require(player.caption == "Night Signal" && !player.drawsCaptions)
    let view = XVPPlayerView(player)
    let styled = view.captionStyle(
      font: .title2.bold(), foreground: .yellow, background: .black)
    let plain = try captionPixels(player, view, size: .large)
    let contrast = try captionPixels(player, styled, size: .large)
    let large = try captionPixels(player, styled, size: .accessibility2)
    print("XVP CAPTION plain=\(plain) contrast=\(contrast) large=\(large)")
    #expect(plain.white > 40 && plain.yellow == 0)
    #expect(contrast.yellow > 40 && contrast.white == 0)
    #expect(contrast.black > plain.black)
    #expect(large.black > contrast.black && large.yellow > contrast.yellow)
    #expect(player.state == .paused && player.caption == "Night Signal")
    try await player.seek(to: 1.5)
    try await wait(player) { player.activeCues.isEmpty }
    let cleared = try captionPixels(player, styled, size: .large)
    #expect(cleared.black == 0 && cleared.yellow == 0)
    try await player.seek(to: 0.5)
    try await wait(player) { player.caption == "Night Signal" }
    try await player.setSubtitles(nil)
    #expect(player.activeCues.isEmpty)
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func externalTimedText(_ path: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: path)
    let style =
      #"s:fontWeight="bold" s:fontStyle="italic" s:textDecoration="underline lineThrough""#
    func document(_ attrs: String) -> Data {
      Data(
        """
        <tt xmlns="http://www.w3.org/ns/ttml"
          xmlns:ttp="http://www.w3.org/ns/ttml#parameter"
          xmlns:s="http://www.w3.org/ns/ttml#styling"
          ttp:contentProfiles="http://www.w3.org/ns/ttml/profile/imsc1.2/text">
          <head><styling><style xml:id="strong" \(attrs)/></styling></head>
          <body><div>
            <p begin="0s" end="1s"><span style="strong">Night Signal</span></p>
            <p begin="1.5s" dur="1s">🌊<span style="strong">海</span><br/>مرحبا &amp; &lt;b&gt;</p>
          </div></body>
        </tt>
        """.utf8)
    }
    var counts: [Int] = []
    var frames: [Data] = []
    let surface = CALayer()
    defer {
      player.software?.layer.removeFromSuperlayer()
      withExtendedLifetime(surface) {}
    }
    // Two identical openings must match before the styling comparison.
    for attrs in ["", "", style] {
      try await player.setSubtitles(document(attrs))
      if let layer = player.software?.layer {
        surface.addSublayer(layer)
        layer.frame = CGRect(x: 0, y: 0, width: 320, height: 180)
      }
      try await player.seek(to: 0.25)
      try await wait(player) { player.caption == "Night Signal" }
      let cue = try #require(player.activeCues.first)
      #expect(cue.decorations == (attrs.isEmpty ? nil : [0, 12, 15]))
      if path == .native {
        let view = XVPPlayerView(player).captionStyle(
          font: .title, foreground: .white, background: .black)
        counts.append(try captionPixels(player, view, size: .large).white)
      } else {
        try await wait(player) {
          player.progress.compositedFrames > 0 && player.progress.displayReady
        }
        #expect(player.software?.pausedPreview(at: player.currentTime) != nil)
        #expect(player.software?.pausedPreview(at: 1.25) == nil)
        let frame = try #require(await player.snapshot())
        frames.append(try #require(frame.dataProvider?.data) as Data)
      }
    }
    if path == .native {
      print("XVP TTML overlay white pixels \(counts)")
      #expect(counts[0] == counts[1])
      #expect(counts[0] > 50 && counts[2] > counts[0] + 50)
    } else {
      let repeatMatches = frames[0] == frames[1]
      #expect(repeatMatches)
      #expect(frames[0].count == frames[2].count)
      let changed = zip(frames[0], frames[2]).filter { abs(Int($0.0) - Int($0.1)) > 20 }.count
      print("XVP TTML submitted preview bytes differing by over 20: \(changed)")
      #expect(changed > 32)
    }
    for bad in [
      Data("<!DOCTYPE tt><tt><body><p dur='1s'>Bad</p></body></tt>".utf8),
      Data("<tt><body><p begin='0s'>Unclosed".utf8),
      Data(repeating: 65, count: 2 * 1024 * 1024 + 1),
    ] {
      await #expect(throws: XVPError.self) { try await player.setSubtitles(bad) }
      #expect(player.caption == "Night Signal")
    }
    let cancelled = Task { try await player.setSubtitles(nil) }
    cancelled.cancel()
    await #expect(throws: CancellationError.self) { try await cancelled.value }
    try await player.seek(to: 1.25)
    try await wait(player) { player.caption == nil }
    #expect(player.software?.pausedPreview(at: 0.25) == nil)
    try await player.seek(to: 1.75)
    try await wait(player) { player.caption == "🌊海\nمرحبا & <b>" }
    #expect(player.activeCues.first?.decorations == [2, 3, 15])
    player.play()
    #expect(player.software?.pausedPreview(at: 1.75) == nil)
    player.pause()
    try await player.setSubtitles(nil)
    #expect(player.activeCues.isEmpty)
    try await player.shutdown()
  }

  private func captionPixels(_ player: XVPPlayer, _ view: XVPPlayerView, size: DynamicTypeSize)
    throws -> (white: Int, yellow: Int, black: Int)
  {
    let overlay = CaptionOverlay(
      cues: player.activeCues, style: view.overlayStyle, showsControls: false
    )
    .frame(width: 640, height: 360)
    .background(Color.gray)
    .dynamicTypeSize(size)
    let renderer = ImageRenderer(content: overlay)
    renderer.scale = 1
    let image = try #require(renderer.cgImage)
    let context = try #require(
      CGContext(
        data: nil, width: 640, height: 360, bitsPerComponent: 8, bytesPerRow: 2560,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.draw(image, in: CGRect(x: 0, y: 0, width: 640, height: 360))
    let pixels = try #require(context.data).assumingMemoryBound(to: UInt8.self)
    var white = 0
    var yellow = 0
    var black = 0
    for i in stride(from: 0, to: 2560 * 360, by: 4) {
      if pixels[i] > 190 && pixels[i + 1] > 160 {
        if pixels[i + 2] > 190 { white += 1 }
        if pixels[i + 2] < 110 { yellow += 1 }
      }
      if max(pixels[i], pixels[i + 1], pixels[i + 2]) < 12 { black += 1 }
    }
    return (white, yellow, black)
  }
}
