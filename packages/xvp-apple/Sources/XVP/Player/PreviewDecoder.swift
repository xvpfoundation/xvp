import CoreGraphics
import CoreMedia
import ImageIO
import Synchronization
import VideoToolbox

/// Turns what Rust found for a position into a small picture, away from the main thread.
actor PreviewDecoder {
  /// Neighbors usually come from the same grid of pictures.
  private var grid: (data: Data, image: CGImage)?
  /// To make a decoder takes longer than one picture does.
  private var decoder: (session: VTDecompressionSession, size: CGSize)?
  /// Whether something newer waits.
  private nonisolated let isLate = Atomic(false)

  func image(_ preview: CorePreview) async -> CGImage? {
    isLate.store(false, ordering: .relaxed)
    switch preview {
    case .image(let data, let cell): return cut(cell, from: data)
    case .pictures(let run): return await last(of: run)
    }
  }

  /// Give up a picture that takes many others.
  nonisolated func hurry() { isLate.store(true, ordering: .relaxed) }

  /// Nobody looks for a picture any more.
  func rest() {
    if let decoder { VTDecompressionSessionInvalidate(decoder.session) }
    decoder = nil
  }

  private func session(for format: CMFormatDescription, _ size: CGSize) -> VTDecompressionSession? {
    if let decoder, decoder.size == size,
      VTDecompressionSessionCanAcceptFormatDescription(
        decoder.session, formatDescription: format)
    {
      return decoder.session
    }
    rest()
    let attributes: [CFString: Any] = [
      kCVPixelBufferWidthKey: Int(size.width), kCVPixelBufferHeightKey: Int(size.height),
    ]
    var created: VTDecompressionSession?
    VTDecompressionSessionCreate(
      allocator: nil, formatDescription: format, decoderSpecification: nil,
      imageBufferAttributes: attributes as CFDictionary, outputCallback: nil,
      decompressionSessionOut: &created)
    decoder = created.map { ($0, size) }
    return created
  }

  private func cut(_ cell: CorePreview.Cell, from data: Data) -> CGImage? {
    if grid?.data != data {
      grid = CGImageSourceCreateWithData(data as CFData, nil)
        .flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) }
        .map { (data, $0) }
    }
    guard let image = grid?.image, cell.columns > 0, cell.rows > 0 else { return nil }
    let width = image.width / cell.columns
    let height = image.height / cell.rows
    return image.cropping(
      to: CGRect(x: cell.column * width, y: cell.row * height, width: width, height: height))
  }

  /// Decode all of them, because each may build on the ones before, and keep only the last.
  private func last(of run: SampleRun) async -> CGImage? {
    guard let format = run.samples.last?.formatDescription else { return nil }
    // Not every pixel is square.
    let full = format.presentationDimensions(usePixelAspectRatio: true, useCleanAperture: false)
    // Upright, the picture is this wide at most.
    let side = run.orientation.turns.isMultiple(of: 2) ? full.width : full.height
    let scale = min(1, 320 / Double(max(side, 1)))
    let size = CGSize(
      width: max(2, Int(full.width * scale)), height: max(2, Int(full.height * scale)))
    guard let session = session(for: format, size) else { return nil }
    for sample in run.samples.dropLast() {
      if isLate.load(ordering: .relaxed) { return nil }
      VTDecompressionSessionDecodeFrame(
        session, sampleBuffer: sample, flags: ._DoNotOutputFrame, infoFlagsOut: nil
      ) { _, _, _, _, _ in }
    }
    let image: CGImage? = await withCheckedContinuation { continuation in
      // The handler is called once for a sample that was taken, and never for another.
      let status = VTDecompressionSessionDecodeFrame(
        session, sampleBuffer: run.samples[run.samples.count - 1], flags: [], infoFlagsOut: nil
      ) { _, _, pixels, _, _ in
        var image: CGImage?
        if let pixels { VTCreateCGImageFromCVPixelBuffer(pixels, options: nil, imageOut: &image) }
        continuation.resume(returning: image)
      }
      if status != noErr { continuation.resume(returning: nil) }
    }
    // The system can take a decoder away, for example when the Mac sleeps.
    if image == nil { rest() }
    return image.flatMap { Self.upright($0, run.orientation) }
  }

  /// What a camera saw, held like the camera.
  private static func upright(_ image: CGImage, _ orientation: CorePreview.Orientation) -> CGImage?
  {
    guard orientation != .init() else { return image }
    let size = CGSize(width: image.width, height: image.height)
    let isTurned = !orientation.turns.isMultiple(of: 2)
    let known = image.colorSpace.flatMap { $0.supportsOutput ? $0 : nil }
    guard
      let space = known ?? CGColorSpace(name: CGColorSpace.sRGB),
      let context = CGContext(
        data: nil, width: isTurned ? image.height : image.width,
        height: isTurned ? image.width : image.height, bitsPerComponent: 8, bytesPerRow: 0,
        space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
    else { return nil }
    context.translateBy(x: CGFloat(context.width) / 2, y: CGFloat(context.height) / 2)
    context.rotate(by: -.pi / 2 * CGFloat(orientation.turns))
    if orientation.mirrored { context.scaleBy(x: -1, y: 1) }
    let place = CGPoint(x: -size.width / 2, y: -size.height / 2)
    context.draw(image, in: CGRect(origin: place, size: size))
    return context.makeImage()
  }
}
