import SwiftUI
import Testing

@testable import XVP

extension CodecTests {
  @MainActor @Test func aKaraokeLineMovesAndFillsAsItPlays() async throws {
    let source = #"""
      [Script Info]
      PlayResX: 600
      PlayResY: 200
      [Events]
      Dialogue: 0,0:00:00.00,0:00:02.00,Default,,0,0,0,,{\an5\fs32\move(150,100,450,100)\1c&HFFFFFF&\2c&H0000FF&\kf200}MMMM
      """#
    let timeline = CaptionTimeline(try await XVPCue.parse(Data(source.utf8)))
    func pixels(at time: Double) throws -> (white: Int, red: Int, x: Int) {
      let overlay = CaptionOverlay(
        cues: timeline.active(at: time), style: .init(), showsControls: false
      )
      .frame(width: 600, height: 200)
      let image = try #require(ImageRenderer(content: overlay).cgImage)
      let pixels = try #require(
        CGContext(
          data: nil, width: 600, height: 200, bitsPerComponent: 8, bytesPerRow: 2400,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      pixels.draw(image, in: CGRect(x: 0, y: 0, width: 600, height: 200))
      let bytes = try #require(pixels.data).assumingMemoryBound(to: UInt8.self)
      var red = 0
      var white = 0
      var x = 0
      for i in 0..<120000 where bytes[i * 4] > 160 {
        if bytes[i * 4 + 1] > 128 { white += 1 } else { red += 1 }
        x += i % 600
      }
      return (white, red, x / max(1, white + red))
    }
    let before = try pixels(at: 0.5)
    let after = try pixels(at: 1.5)
    #expect(before.red > before.white && before.white > 0)
    #expect(after.white > after.red && after.red > 0)
    #expect(after.x - before.x > 130)
    #expect(try pixels(at: 0.5).white == before.white)
  }

  @Test func legacyPlacement() throws {
    let json = #"{"x":0.1,"y":0.3,"anchorX":0.5,"anchorY":1}"#
    let point = try JSONDecoder().decode(XVPCue.Placement.self, from: Data(json.utf8))
    #expect(point.direction == .horizontal && point.align == 0.5 && point.region == nil)
  }

  /// The same rows are in `CueLayoutTest.kt`.
  @Test(arguments: [
    // The settings of the cue, its text, and where the anchor and the lines are.
    ("align:start", "Where?", 0, 0, 0),
    ("align:start", "- 😀 Hello مرحبا", 0, 0, 0),
    ("align:start", "أين؟", 1, 0, 1),
    ("align:start", "- 😀 איפה Paul?", 1, 0, 1),
    ("align:start", "\u{2066}XVP\u{2069} مرحباً", 1, 0, 1),
    ("align:start", "\u{2067}שלום\u{2069} Hello", 0, 0, 0),
    ("align:end", "\u{2068}A\u{2067}ד\u{2069}\u{2069} شكراً", 0, 0, 0),
    ("align:start", "\u{2067}שלום", 0, 0, 0),
    ("align:start", "123\nשלום", 0, 0, 0),
    ("align:end", "أين؟", 0, 0, 0),
    // What says left means left.
    ("align:left", "أين؟", 0, 0, 0),
    ("align:right", "أين؟", 1, 0, 1),
    ("align:start position:20%,line-left", "أين؟", 0, 0, 1),
    // Columns begin at the top.
    ("vertical:rl align:start", "どこ？", 1, 0, 0),
    ("vertical:rl align:start", "أين؟", 1, 1, 1),
  ])
  func startOfALine(
    _ settings: String, _ text: String, _ anchorX: Double, _ anchorY: Double, _ align: Double
  ) async throws {
    let script = "WEBVTT\n\n00:00.000 --> 00:01.000 line:0 \(settings)\n\(text)"
    let place = try #require(try await XVPCue.parse(Data(script.utf8)).first?.placement)
    #expect((place.anchorX, place.anchorY) == (anchorX, anchorY))
    #expect(place.align == align)
  }

  @Test(arguments: ["start", "end", "left", "right"])
  @MainActor func eachLineHasItsOwnDirection(_ align: String) async throws {
    let source = """
      WEBVTT

      00:00.000 --> 00:01.000 size:90% position:50%,center align:\(align)
      <b>Hello</b>
      مرحباً
      """
    let cues = try await XVPCue.parse(Data(source.utf8))
    for direction in [LayoutDirection.leftToRight, .rightToLeft] {
      let view = PositionedCaptions(
        cues: cues, style: CaptionAppearance(font: .system(size: 24)), bottomInset: 0
      )
      .frame(width: 460, height: 160).background(.black)
      .environment(\.layoutDirection, direction)
      let image = try #require(ImageRenderer(content: view).cgImage)
      let ctx = try #require(
        CGContext(
          data: nil, width: 460, height: 160, bitsPerComponent: 8, bytesPerRow: 460,
          space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0))
      ctx.draw(image, in: CGRect(x: 0, y: 0, width: 460, height: 160))
      let pixels = try #require(ctx.data).assumingMemoryBound(to: UInt8.self)
      let ink = (0..<460 * 160).filter { pixels[$0] > 128 }
      // The vowel above the Arabic letters can reach past the midpoint.
      let first = try #require(ink.first) / 460
      let rows = Set(ink.map { $0 / 460 })
      let gap = try #require((first..<160).first { !rows.contains($0) })
      let english = ink.filter { $0 / 460 < gap }
      let arabic = ink.filter { $0 / 460 > gap }
      #expect(!english.isEmpty && !arabic.isEmpty)
      #expect(english.allSatisfy { ($0 % 460 < 230) == (align == "start" || align == "left") })
      #expect(arabic.allSatisfy { ($0 % 460 < 230) == (align == "end" || align == "left") })
    }
  }

  @Test @MainActor func arabicBeginsOnTheRight() async throws {
    func middle(_ settings: String) async throws -> Double {
      let place = "size:90% position:50%,center \(settings)"
      let script = "WEBVTT\n\n00:00.000 --> 00:01.000 \(place)\nأين؟"
      let cues = try await XVPCue.parse(Data(script.utf8))
      let view = PositionedCaptions(cues: cues, style: .init(), bottomInset: 0)
        .frame(width: 600, height: 200).background(.black)
      let image = try #require(ImageRenderer(content: view).cgImage)
      let pixels = try #require(
        CGContext(
          data: nil, width: 600, height: 200, bitsPerComponent: 8, bytesPerRow: 2400,
          space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      pixels.draw(image, in: CGRect(x: 0, y: 0, width: 600, height: 200))
      let bytes = try #require(pixels.data).assumingMemoryBound(to: UInt8.self)
      let lit = (0..<600 * 200).filter { bytes[4 * $0] > 128 }.map { Double($0 % 600) }
      return try lit.reduce(0, +) / Double(#require(lit.isEmpty ? nil : lit.count))
    }
    #expect(try await middle("align:start") > 400)
    #expect(try await middle("align:end") < 200)
    #expect(try await middle("align:left") < 200)
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func placedSubtitles(_ path: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip, decoding: path)
    try await player.seek(to: 0.5)
    let worker = player.software?.worker
    func render(_ body: String, width: Int = 480, height: Int = 240) async throws -> Set<Int> {
      try await player.setSubtitles(Data(("WEBVTT\n\n" + body).utf8), overlay: true)
      #expect(!player.drawsCaptions && player.state == .paused)
      #expect(player.software?.worker == worker)
      let view = CaptionLayers(player: player, style: .init(), showsControls: false)
        .frame(width: CGFloat(width), height: CGFloat(height)).background(.black)
      let image = try #require(ImageRenderer(content: view).cgImage)
      let ctx = try #require(
        CGContext(
          data: nil, width: width, height: height, bitsPerComponent: 8,
          bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),
          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
      ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
      let bytes = try #require(ctx.data).assumingMemoryBound(to: UInt8.self)
      var mask = Set<Int>()
      for i in 0..<(width * height) where bytes[4 * i] > 128 { mask.insert(i) }
      return mask
    }
    let stamp = "00:00.000 --> 00:01.000 "
    for flow in ["lr", "rl"] {
      let cue = stamp + "vertical:" + flow + " position:50%,center line:25% size:75%\n一二三四五六"
      let mask = try await render(cue)
      let x = mask.map { $0 % 480 }
      let y = mask.map { $0 / 480 }
      let x0 = x.min() ?? 0
      let x1 = x.max() ?? 0
      let y0 = y.min() ?? 0
      let y1 = y.max() ?? 0
      print(
        "XVP VERTICAL path=\(path) flow=\(flow) x=\(x0)-\(x1) y=\(y0)-\(y1) ink=\(mask.count)")
      #expect(mask.count > 60 && y1 - y0 > 65 && x1 - x0 < 40)
      #expect(flow == "lr" ? x1 < 240 : x0 > 240)
      #if os(tvOS)
        let large = try await render(cue, width: 1920, height: 1080)
        let xs = large.map { $0 % 1920 }
        let ys = large.map { $0 / 1920 }
        let left = try #require(xs.min())
        let right = try #require(xs.max())
        let extent = try #require(ys.max()) - (ys.min() ?? 0)
        print(
          "XVP TVCOLUMN path=\(path) flow=\(flow) x=\(left)-\(right) height=\(extent) ink=\(large.count)"
        )
        #expect(large.count > mask.count * 2 && extent > 160 && right - left < 60)
        #expect(flow == "lr" ? right < 960 : left > 960)
      #endif
    }
    let same = stamp + "position:50%,center line:50%,center\nABC"
    let single = try await render(same)
    let both = try await render(same + "\n\n" + same)
    let extra = both.subtracting(single)
    let rows = Set(single.map { $0 / 480 })
    print("XVP COLLISION single=\(single.count) double=\(both.count) extra=\(extra.count)")
    #expect(single.count > 40 && single.isSubset(of: both))
    #expect(extra.count > single.count * 8 / 10 && rows.isDisjoint(with: extra.map { $0 / 480 }))
    let region =
      "REGION\nid:zone\nregionanchor:0%,0%\nviewportanchor:10%,10%\nwidth:40%\nlines:1\nscroll:up\n\n"
    let first = stamp + "region:zone\nABC"
    let last = stamp + "region:zone\nWWW"
    let old = try await render(region + first)
    let recent = try await render(region + last)
    let stacked = try await render(region + first + "\n\n" + last)
    print(
      "XVP REGION first=\(old.count) latest=\(recent.count) stacked=\(stacked.count) diff=\(stacked.symmetricDifference(recent).count)"
    )
    #expect(old != recent && recent.count > 40 && stacked == recent)
    #expect(stacked.allSatisfy { $0 % 480 < 240 && $0 / 480 < 100 })
    #expect(player.caption == "ABC\nWWW")
    try await player.seek(to: 1.5)
    try await wait(player) { player.caption == nil }
    try await player.setSubtitles(nil, overlay: true)
  }
}
