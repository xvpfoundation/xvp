import CoreGraphics

private enum StampError: Error { case missing, unreadable }

// Decode the two complementary rows independently of the timestamps.
func stamp(_ image: CGImage?) throws -> Int {
  guard let image else { throw StampError.missing }
  guard
    let context = CGContext(
      data: nil, width: 176, height: 144, bitsPerComponent: 8, bytesPerRow: 176,
      space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
  else { throw StampError.unreadable }
  context.draw(image, in: CGRect(x: 0, y: 0, width: 176, height: 144))
  guard let pixels = context.data?.assumingMemoryBound(to: UInt8.self) else {
    throw StampError.unreadable
  }
  var result = 0
  for bit in 0..<8 {
    let start = 176 * 8 + 16 * bit + 8
    let top = Int(pixels[start])
    let bottom = Int(pixels[start + 176 * 16])
    guard abs(top - bottom) >= 128 else { throw StampError.unreadable }
    if top > bottom { result |= 1 << bit }
  }
  return result
}
