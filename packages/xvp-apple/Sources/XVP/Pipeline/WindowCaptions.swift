import AVFoundation
import CoreGraphics
import CoreText
import Foundation
import MediaAccessibility
import XVPBridge

#if os(macOS)
  import AppKit
  private typealias CaptionFont = NSFont
#else
  import UIKit
  private typealias CaptionFont = UIFont
#endif

/// Picture subtitles and text for the system’s small window. Each output picture asks for
/// its own presentation time. The clock of the view is behind the decoder.
struct WindowText: Sendable {
  var pictures: DiscSubtitles?
  var primary: CaptionTimeline?
  var embeddedPrimary = true
  var delay: Double = 0
  var secondary: CaptionTimeline?
  var embeddedSecondary = false
  var secondaryDelay: Double = 0
  var ink: UInt32 = 0xffff_ffff
  var background: UInt32 = 0xc800_0000
  var size: CGFloat = 30
  var followsSystem = false
  var edge = SubtitleStyle.Edge.none
}

/// Used by one pipeline on its serial queue. The mask is reused until the words change.
final class WindowCaptions {
  private let text: WindowText
  private let bottom = CaptionMask()
  private let top = CaptionMask()

  init(_ text: WindowText) { self.text = text }

  func isMissing(_ news: News) -> Bool {
    switch news {
    case .cues(let cues) where text.embeddedPrimary && text.primary == nil:
      bottom.last != WindowLine(cues)
    case .secondCues(let cues) where text.embeddedSecondary:
      top.last != WindowLine(cues)
    default: false
    }
  }

  private var pool: OpaquePointer?

  deinit {
    if let pool { xvp_apple_v1_window_close(pool) }
  }

  /// The reader has decoded the frame already. Leave it untouched when there is
  /// no line to show, and copy it before drawing if the decoder can refer to it.
  func copy(
    _ picture: CMSampleBuffer, cues: CaptionTimeline, second: CaptionTimeline? = nil,
    composited: Bool
  ) -> CMSampleBuffer {
    let time = picture.presentationTimeStamp.seconds
    let embedded =
      text.embeddedPrimary && text.primary == nil && !composited
      ? WindowLine(cues.active(at: time - text.delay)) : WindowLine()
    let translation =
      text.embeddedSecondary
      ? WindowLine(second?.active(at: time - text.secondaryDelay) ?? []) : WindowLine()
    let pair = draw(at: time, embedded: embedded, translation: translation)
    let visible =
      pair.bottom.pictures.map { xvp_apple_v1_sup_visible($0, pair.bottom.seconds) != 0 } ?? false
    guard pair.bottom.pixels != nil || pair.top.pixels != nil || visible,
      let pixels = picture.imageBuffer
    else { return picture }
    if pool == nil { pool = xvp_apple_v1_window_open() }
    guard let pool else { return picture }
    return withExtendedLifetime((self, pixels)) {
      let raw = Unmanaged.passUnretained(pixels).toOpaque()
      guard
        let result = xvp_apple_v1_window_caption_pair(
          pool, raw, time, picture.duration.seconds, pair
        )
      else { return picture }
      return Unmanaged<CMSampleBuffer>.fromOpaque(result).takeRetainedValue()
    }
  }

  func draw(at time: Double, embedded: WindowLine = .init(), translation: WindowLine = .init())
    -> XVPCaptionPair
  {
    let first = text.primary.map { WindowLine($0.active(at: time - text.delay)) }
    let second = text.secondary.map { WindowLine($0.active(at: time - text.secondaryDelay)) }
    var mask = bottom.draw(first ?? (text.embeddedPrimary ? embedded : .init()), style: text)
    mask.pictures = text.pictures?.track
    mask.seconds = time - text.delay
    let other = top.draw(second ?? (text.embeddedSecondary ? translation : .init()), style: text)
    return XVPCaptionPair(bottom: mask, top: other, bottomEdge: bottom.edge, topEdge: top.edge)
  }
}

struct WindowLine: Equatable {
  var text = ""
  var decorations: [UInt16] = []

  init(_ line: XVPCaptionLine) {
    text = String(line.text)
    decorations = Array(UnsafeBufferPointer(start: line.decorations, count: Int(line.count)))
  }

  init(_ cues: [XVPCue] = []) {
    for cue in cues {
      if !text.isEmpty { text += "\n" }
      if let runs = cue.decorations, runs.count.isMultiple(of: 3) {
        let base = text.utf16.count
        for i in stride(from: 0, to: runs.count, by: 3) {
          decorations.append(UInt16(clamping: base + Int(runs[i])))
          decorations.append(UInt16(clamping: base + Int(runs[i + 1])))
          decorations.append(runs[i + 2])
        }
      }
      text += cue.text
    }
  }
}

/// One language can change while the other is still on the same line.
private final class CaptionMask {
  private(set) var last = WindowLine()
  private var mask = XVPCaptionMask()
  private var pixels: NSMutableData?
  private var outline: NSMutableData?
  var edge: UnsafePointer<UInt8>? { outline?.bytes.assumingMemoryBound(to: UInt8.self) }

  func draw(_ line: WindowLine, style: WindowText) -> XVPCaptionMask {
    if last != line {
      last = line
      pixels = nil
      outline = nil
      mask = line.text.isEmpty ? XVPCaptionMask() : render(line, style)
    }
    return mask
  }

  /// Core Text shapes the line in its own writing direction, including mixed scripts.
  private func render(_ line: WindowLine, _ text: WindowText) -> XVPCaptionMask {
    let pointSize = min(46, max(20, text.size))
    let font: CTFont
    if text.followsSystem {
      let face = MACaptionAppearanceCopyFontDescriptorForStyle(.user, nil, .default)
        .takeRetainedValue()
      font = CTFontCreateWithFontDescriptor(face, pointSize, nil)
    } else {
      font = CaptionFont.systemFont(ofSize: pointSize, weight: .medium) as CTFont
    }
    var center = CTTextAlignment.center
    let paragraph = withUnsafePointer(to: &center) { alignment in
      var setting = CTParagraphStyleSetting(
        spec: .alignment, valueSize: MemoryLayout<CTTextAlignment>.size, value: alignment)
      return CTParagraphStyleCreate(&setting, 1)
    }
    let attributes: [NSAttributedString.Key: Any] = [
      .init(kCTFontAttributeName as String): font,
      .init(kCTForegroundColorAttributeName as String): CGColor(gray: 1, alpha: 1),
      .init(kCTParagraphStyleAttributeName as String): paragraph,
    ]
    let words = NSMutableAttributedString(
      string: String(line.text.prefix(2048)), attributes: attributes)
    let runs = line.decorations
    for i in stride(from: 0, to: runs.count - 2, by: 3) {
      let start = Int(runs[i])
      let end = min(words.length, Int(runs[i + 1]))
      guard start < end else { continue }
      let range = NSRange(location: start, length: end - start)
      let flags = runs[i + 2]
      var traits: CTFontSymbolicTraits = []
      if flags & 1 != 0 { traits.insert(.traitBold) }
      if flags & 2 != 0 { traits.insert(.traitItalic) }
      if !traits.isEmpty {
        // The system medium face keeps its explicit weight even with the bold trait.
        var face = CTFontCreateCopyWithSymbolicTraits(font, 0, nil, traits, traits) ?? font
        if traits.contains(.traitBold), !CTFontGetSymbolicTraits(face).contains(.traitBold) {
          let descriptor = CTFontDescriptorCreateCopyWithAttributes(
            CTFontCopyFontDescriptor(face),
            [kCTFontTraitsAttribute: [kCTFontWeightTrait: CaptionFont.Weight.bold.rawValue]]
              as CFDictionary)
          face = CTFontCreateWithFontDescriptor(descriptor, pointSize, nil)
        }
        words.addAttribute(.init(kCTFontAttributeName as String), value: face, range: range)
      }
      if flags & 4 != 0 {
        words.addAttribute(.init(kCTUnderlineStyleAttributeName as String), value: 1, range: range)
      }
    }
    let setter = CTFramesetterCreateWithAttributedString(words)
    let range = CFRange(location: 0, length: 0)
    let limit = CGSize(width: 576, height: 304)
    let fit = CTFramesetterSuggestFrameSizeWithConstraints(setter, range, nil, limit, nil)
    let width = min(600, Int(ceil(fit.width)) + 24)
    let height = min(320, Int(ceil(fit.height)) + 16)
    guard let data = NSMutableData(length: width * height),
      let context = CGContext(
        data: data.mutableBytes, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)
    else { return XVPCaptionMask() }
    let rect = CGRect(x: 12, y: 8, width: width - 24, height: height - 16)
    let path = CGPath(rect: rect, transform: nil)
    let frame = CTFramesetterCreateFrame(setter, range, path, nil)
    CTFrameDraw(frame, context)
    if text.edge != .none, text.background >> 24 == 0,
      let shade = NSMutableData(length: width * height),
      let shadow = CGContext(
        data: shade.mutableBytes, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)
    {
      let offset = max(1, pointSize / 22)
      switch text.edge {
      case .outline:
        shadow.setStrokeColor(gray: 1, alpha: 1)
        shadow.setLineJoin(.round)
        shadow.setLineWidth(offset * 2)
        shadow.setTextDrawingMode(.fillStroke)
      case .shadow:
        shadow.setShadow(
          offset: CGSize(width: offset, height: -offset), blur: offset * 2,
          color: CGColor(gray: 1, alpha: 1))
      case .raised: shadow.translateBy(x: offset, y: -offset)
      case .depressed: shadow.translateBy(x: -offset, y: offset)
      case .none: break
      }
      CTFrameDraw(frame, shadow)
      outline = shade
    }
    pixels = data
    return XVPCaptionMask(
      pixels: data.bytes.assumingMemoryBound(to: UInt8.self), width: UInt32(width),
      height: UInt32(height), ink: text.ink, background: text.background, pictures: nil, seconds: 0)
  }
}
