import SwiftUI
import Testing

@testable import XVP

/// The line that shows where the player is.
@MainActor struct TimelineTests {
  private let chapters = [
    Chapter(title: "Start", start: 0, end: 25), Chapter(title: "Middle", start: 25, end: 50),
    Chapter(title: "Credits", start: 80, end: 100),
  ]

  @Test func aGapMarksWhereAChapterBegins() {
    #expect(Rail.gaps(chapters, in: 0...100, width: 200) == [50, 160])
    #expect(Rail.gaps(chapters, in: 40...90, width: 100) == [80])
    #expect(Rail.gaps([], in: 0...100, width: 200).isEmpty)
    // Two that begin together, and two that are too close for a line this short.
    #expect(Rail.gaps(chapters + chapters, in: 0...100, width: 200) == [50, 160])
    let short = Chapter(title: "", start: 26, end: 27)
    #expect(Rail.gaps(chapters + [short], in: 0...100, width: 200).isEmpty)
    // A file can say anything.
    let odd = [Double.nan, .infinity, -5, 0].map { Chapter(title: "", start: $0, end: $0) }
    #expect(Rail.gaps(odd, in: 0...100, width: 200).isEmpty)
    #expect(Rail.gaps(chapters, in: 5...5, width: 200).isEmpty)
    #expect(Rail.gaps(chapters, in: 0...100, width: 0).isEmpty)
    let many = (0..<100_000).map { Chapter(title: "", start: Double($0) / 1000, end: 100) }
    #expect(Rail.gaps(many, in: 0...100, width: 1000).isEmpty)
  }

  @Test func aPositionHasAChapter() {
    var info = MediaInfo()
    info.chapters = chapters
    #expect(info.chapter(at: 25)?.title == "Middle")
    #expect(info.chapter(at: 24.9)?.title == "Start")
    #expect(info.chapter(at: 60) == nil)
    #expect(info.chapter(at: -1) == nil)
  }

  @Test func theGapIsDrawn() throws {
    let rail = Rail(
      range: 0...100, position: 60, loaded: [0..<100], chapters: chapters, isExpanded: true
    )
    .foregroundStyle(.white).frame(width: 200)
    let image = try #require(ImageRenderer(content: rail).cgImage)
    #expect(try opacity(of: image, at: 30) == 255)
    #expect(try opacity(of: image, at: 50) == 0)
    #expect(try opacity(of: image, at: 70) == 255)
    #expect(try opacity(of: image, at: 140) > 0)
    #expect(try opacity(of: image, at: 160) == 0)
  }

  private func opacity(of image: CGImage, at x: Int) throws -> UInt8 {
    var pixel: [UInt8] = [0, 0, 0, 0]
    let context = try #require(
      CGContext(
        data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.draw(
      image, in: CGRect(x: -x, y: -image.height / 2, width: image.width, height: image.height))
    return pixel[3]
  }
}
