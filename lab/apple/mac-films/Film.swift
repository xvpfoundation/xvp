import AVFoundation
import VideoToolbox

// Only the package itself sees the layer that it shows.
@testable import XVP

/// A player with a film, seen from outside.
@MainActor protocol Film: AnyObject {
  var layer: CALayer { get }
  /// The picture that the system has on the screen.
  var picture: CVPixelBuffer? { get }
  func open(_ url: URL) async throws
  func play(at rate: Double)
  func seek(to time: Double) async throws
  /// How many pictures there were, and how many of them came too late. Nil if nobody tells.
  func counts() async -> (all: Int, dropped: Int)?
}

@MainActor final class XVPFilm: Film {
  let player = Player()
  private let empty = CALayer()

  init() { player.isMuted = true }

  private var samples: AVSampleBufferDisplayLayer? {
    guard case .samples(let layer) = player.surface else { return nil }
    return layer
  }
  var layer: CALayer { samples ?? empty }
  var picture: CVPixelBuffer? { samples?.sampleBufferRenderer.displayedPixelBuffer() }

  func open(_ url: URL) async throws { try await player.open(url) }
  func play(at rate: Double) {
    player.rate = rate
    player.play()
  }
  func seek(to time: Double) async throws { try await player.seek(to: time) }

  func counts() async -> (all: Int, dropped: Int)? {
    let metrics = await samples?.sampleBufferRenderer.videoPerformanceMetrics
    return metrics.map { ($0.totalNumberOfFrames, $0.numberOfDroppedFrames) }
  }
}

@MainActor final class SystemFilm: Film {
  private let player = AVPlayer()
  private let screen = AVPlayerLayer()

  init() {
    player.isMuted = true
    screen.player = player
  }

  var layer: CALayer { screen }
  var picture: CVPixelBuffer? { screen.displayedPixelBuffer() }

  func open(_ url: URL) async throws {
    player.replaceCurrentItem(with: AVPlayerItem(url: url))
  }
  func play(at rate: Double) { player.playImmediately(atRate: Float(rate)) }
  func seek(to time: Double) async throws {
    let target = CMTime(seconds: time, preferredTimescale: 60_000)
    _ = await player.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
  }
  func counts() async -> (all: Int, dropped: Int)? { nil }
}

/// Reads the number of a picture, which `mac-films.mjs` writes into the lower edge as boxes.
struct NumberReader {
  private static let bits = 14
  private static let (width, height) = (960, 540)
  private let session: VTPixelTransferSession
  private let copy: CVPixelBuffer

  init() {
    var session: VTPixelTransferSession?
    var copy: CVPixelBuffer?
    VTPixelTransferSessionCreate(allocator: nil, pixelTransferSessionOut: &session)
    // A picture for the screen can have a layout that no program reads.
    let format = kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
    CVPixelBufferCreate(nil, Self.width, Self.height, format, nil, &copy)
    guard let session, let copy else { fatalError("There is no memory for a picture.") }
    (self.session, self.copy) = (session, copy)
  }

  func number(in picture: CVPixelBuffer) -> Int {
    VTPixelTransferSessionTransferImage(session, from: picture, to: copy)
    CVPixelBufferLockBaseAddress(copy, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(copy, .readOnly) }
    let bytes = CVPixelBufferGetBaseAddressOfPlane(copy, 0)!.assumingMemoryBound(to: UInt8.self)
    let row = CVPixelBufferGetBytesPerRowOfPlane(copy, 0)
    return (0..<Self.bits).reduce(0) { number, bit in
      let x = Int((0.065 + 0.065 * Double(bit)) * Double(Self.width))
      let y = Int(0.93 * Double(Self.height))
      let points = [(x, y), (x - 8, y - 8), (x + 8, y - 8), (x - 8, y + 8), (x + 8, y + 8)]
      let light = points.reduce(0) { $0 + Int(bytes[$1.1 * row + $1.0]) }
      return light > 110 * points.count ? number | 1 << bit : number
    }
  }
}

/// Reads the boxes in the bottom twelfth of a picture from the fault server.
extension NumberReader {
  func stormNumber(in picture: CVPixelBuffer) -> Int? {
    guard VTPixelTransferSessionTransferImage(session, from: picture, to: copy) == noErr else {
      return nil
    }
    guard CVPixelBufferLockBaseAddress(copy, .readOnly) == kCVReturnSuccess else { return nil }
    defer { CVPixelBufferUnlockBaseAddress(copy, .readOnly) }
    guard let base = CVPixelBufferGetBaseAddressOfPlane(copy, 0) else { return nil }
    let stride = CVPixelBufferGetBytesPerRowOfPlane(copy, 0)
    func light(_ column: Int) -> UInt8 {
      let x = (2 * column + 1) * Self.width / 32
      return base.load(fromByteOffset: (23 * Self.height / 24) * stride + x, as: UInt8.self)
    }
    guard light(0) > 180, light(1) < 70 else { return nil }
    return (0..<10).reduce(0) { light($1 + 2) > 128 ? $0 | (1 << $1) : $0 }
  }
}
