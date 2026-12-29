import AVFoundation
import CoreGraphics
import CoreText
import Foundation
import XVPBridge

/// Picture subtitles and text for the system’s small window. Each output picture asks for
/// its own presentation time. The clock of the view is behind the decoder.
struct WindowText: Sendable {
  var pictures: DiscSubtitles?
  var primary: CaptionTimeline?
  var delay: Double = 0
  var secondary: CaptionTimeline?
  var embeddedSecondary = false
  var secondaryDelay: Double = 0
  var ink: UInt32 = 0xffff_ffff
  var background: UInt32 = 0xc800_0000
  var size: CGFloat = 33
}

/// Used by one pipeline on its serial queue. The mask is reused until the words change.
final class WindowCaptions {
  private let text: WindowText
  private var last = ""
  private var mask = XVPCaptionMask()
  private var pixels: NSMutableData?

  init(_ text: WindowText) { self.text = text }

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
      text.pictures == nil && text.primary == nil && !composited
      ? cues.active(at: time - text.delay).map(\.text).joined(separator: "\n") : ""
    let mask = draw(at: time, embedded: embedded, second: text.embeddedSecondary ? second : nil)
    let visible = mask.pictures.map { xvp_apple_v1_sup_visible($0, mask.seconds) != 0 } ?? false
    guard mask.pixels != nil || visible, let pixels = picture.imageBuffer else { return picture }
    if pool == nil { pool = xvp_apple_v1_window_open() }
    guard let pool else { return picture }
    return withExtendedLifetime((self, pixels)) {
      let raw = Unmanaged.passUnretained(pixels).toOpaque()
      guard
        let result = xvp_apple_v1_window_positioned_picture(
          pool, raw, time, picture.duration.seconds, mask, composited && text.primary == nil ? 1 : 0
        )
      else { return picture }
      return Unmanaged<CMSampleBuffer>.fromOpaque(result).takeRetainedValue()
    }
  }

  func draw(at time: Double, embedded: String, second: CaptionTimeline? = nil) -> XVPCaptionMask {
    let primary = text.primary?.active(at: time - text.delay).map(\.text).joined(separator: "\n")
    let secondary =
      (text.secondary ?? second)?.active(at: time - text.secondaryDelay).map(\.text) ?? []
    let fallback =
      (text.pictures == nil && primary == nil) || text.embeddedSecondary ? embedded : ""
    let lines = ([primary ?? "", fallback] + secondary).filter { !$0.isEmpty }.joined(
      separator: "\n")
    if last != lines {
      last = lines
      pixels = nil
      mask = lines.isEmpty ? XVPCaptionMask() : render(String(lines.prefix(2048)))
    }
    mask.pictures = text.pictures?.track
    mask.seconds = time - text.delay
    return mask
  }

  /// Core Text shapes the line in its own writing direction, including mixed scripts.
  private func render(_ string: String) -> XVPCaptionMask {
    let pointSize = min(46, max(24, text.size))
    guard let font = CTFontCreateUIFontForLanguage(.emphasizedSystem, pointSize, nil) else {
      return XVPCaptionMask()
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
    let words = NSAttributedString(string: string, attributes: attributes)
    let setter = CTFramesetterCreateWithAttributedString(words)
    let range = CFRange(location: 0, length: 0)
    let limit = CGSize(width: 570, height: 296)
    let fit = CTFramesetterSuggestFrameSizeWithConstraints(setter, range, nil, limit, nil)
    let width = min(600, Int(ceil(fit.width)) + 30)
    let height = min(320, Int(ceil(fit.height)) + 24)
    guard let data = NSMutableData(length: width * height),
      let context = CGContext(
        data: data.mutableBytes, width: width, height: height, bitsPerComponent: 8,
        bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)
    else { return XVPCaptionMask() }
    let rect = CGRect(x: 12, y: 8, width: width - 24, height: height - 16)
    let path = CGPath(rect: rect, transform: nil)
    CTFrameDraw(CTFramesetterCreateFrame(setter, range, path, nil), context)
    pixels = data
    return XVPCaptionMask(
      pixels: data.bytes.assumingMemoryBound(to: UInt8.self), width: UInt32(width),
      height: UInt32(height), ink: text.ink, background: text.background, pictures: nil, seconds: 0)
  }
}
