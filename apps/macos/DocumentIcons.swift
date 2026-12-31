import AppKit
import UniformTypeIdentifiers

// Finder can keep its own movie and music icons for system types. Give those
// types a document icon without redeclaring Apple's identifiers.
let resources = URL(filePath: CommandLine.arguments[1], directoryHint: .isDirectory)
let info = resources.deletingLastPathComponent().appending(path: "Info.plist")
let plist =
  try PropertyListSerialization.propertyList(
    from: Data(contentsOf: info), format: nil) as? [String: Any]
guard let documents = plist?["CFBundleDocumentTypes"] as? [[String: Any]],
  let badge = NSImage(contentsOf: resources.appending(path: "XVP.icns"))?.cgImage(
    forProposedRect: nil, context: nil, hints: nil)
else { throw CocoaError(.fileReadCorruptFile) }

func document(_ label: String, points: Int, scale: Int) throws -> CGImage {
  let pixels = points * scale
  guard let space = CGColorSpace(name: CGColorSpace.sRGB),
    let context = CGContext(
      data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
      space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
  else { throw CocoaError(.fileWriteUnknown) }

  NSGraphicsContext.saveGraphicsState()
  defer { NSGraphicsContext.restoreGraphicsState() }
  NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
  let unit = CGFloat(pixels) / 128
  context.scaleBy(x: unit, y: unit)

  let page = CGMutablePath()
  page.move(to: CGPoint(x: 26, y: 119))
  page.addLine(to: CGPoint(x: 76, y: 119))
  page.addLine(to: CGPoint(x: 106, y: 89))
  page.addArc(tangent1End: CGPoint(x: 106, y: 9), tangent2End: CGPoint(x: 22, y: 9), radius: 4)
  page.addArc(tangent1End: CGPoint(x: 22, y: 9), tangent2End: CGPoint(x: 22, y: 119), radius: 4)
  page.addArc(tangent1End: CGPoint(x: 22, y: 119), tangent2End: CGPoint(x: 76, y: 119), radius: 4)
  page.closeSubpath()
  let fold = CGMutablePath()
  fold.move(to: CGPoint(x: 76, y: 119))
  fold.addArc(tangent1End: CGPoint(x: 76, y: 89), tangent2End: CGPoint(x: 106, y: 89), radius: 4)
  fold.addLine(to: CGPoint(x: 106, y: 89))
  fold.closeSubpath()

  func fill(_ shape: CGPath, blur: CGFloat, angle: CGFloat) {
    context.saveGState()
    context.setShadow(
      offset: CGSize(width: 0, height: -unit), blur: blur * unit,
      color: NSColor.black.withAlphaComponent(0.3).cgColor)
    NSColor.white.setFill()
    context.addPath(shape)
    context.fillPath()
    context.restoreGState()
    NSGradient(starting: .white, ending: NSColor(white: 0.91, alpha: 1))?
      .draw(in: NSBezierPath(cgPath: shape), angle: angle)
  }
  fill(page, blur: 3, angle: 40)
  context.addPath(page)
  context.clip()
  fill(fold, blur: 6, angle: 65)

  let side: CGFloat = points <= 32 ? 78 : 52
  context.interpolationQuality = .high
  context.draw(badge, in: CGRect(x: 64 - side / 2, y: 64 - side / 2, width: side, height: side))
  if points > 32 && !label.isEmpty {
    let title = NSAttributedString(
      string: label,
      attributes: [
        .font: NSFont.systemFont(ofSize: 16, weight: .light),
        .foregroundColor: NSColor(white: 0.60, alpha: 1),
      ])
    title.draw(at: CGPoint(x: 64 - title.size().width / 2, y: 13))
  }
  guard let image = context.makeImage() else { throw CocoaError(.fileWriteUnknown) }
  return image
}

let files = Set(documents.compactMap { $0["CFBundleTypeIconFile"] as? String })
for file in files where file.hasPrefix("Media") {
  let url = resources.appending(path: file)
  let label = String(url.deletingPathExtension().lastPathComponent.dropFirst("Media-".count))
  let sizes = [16, 32, 128, 256]
  guard
    let output = CGImageDestinationCreateWithURL(
      url as CFURL, UTType.icns.identifier as CFString, sizes.count * 2, nil)
  else { throw CocoaError(.fileWriteUnknown) }
  for points in sizes {
    for scale in 1...2 {
      let dpi = [kCGImagePropertyDPIWidth: scale * 72, kCGImagePropertyDPIHeight: scale * 72]
      let image = try document(label, points: points, scale: scale)
      CGImageDestinationAddImage(output, image, dpi as CFDictionary)
    }
  }
  guard CGImageDestinationFinalize(output) else { throw CocoaError(.fileWriteUnknown) }
}
