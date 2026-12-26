import CoreImage
import Observation

/// An independent raster of a submitted reader picture. Its timestamp can
/// lead the playhead by the render queue's lookahead.
public struct XVPRenderedPicture: Sendable {
  /// The finished picture.
  public let image: CGImage
  /// The time of the picture in presentation seconds.
  public let time: TimeInterval
}

/// Optional output for a custom preview or independent display. XVP retains
/// at most one pending input while the filter processes a previous picture.
@MainActor @Observable
public final class XVPPictureOutput {
  /// Makes a new picture out of each one. It runs outside the main actor.
  public typealias Filter = @Sendable (CIImage) -> CIImage
  /// The newest finished picture. Nil until there is one, and again after a seek.
  public private(set) var latest: XVPRenderedPicture?
  /// How many pictures were finished since the last seek or change of the source.
  public private(set) var rendered = 0
  /// How many pictures were left out, because a newer one came before the filter was free.
  public private(set) var superseded = 0
  /// How many pictures could not be made.
  public private(set) var failures = 0

  private struct Input: Sendable {
    let image: CIImage
    let time: TimeInterval
  }
  typealias Renderer = @MainActor @Sendable (CIImage, Double) async -> CGImage?
  private let renderer: Renderer
  @ObservationIgnored private var pending: Input?
  @ObservationIgnored private var running = false
  @ObservationIgnored private var epoch = UUID()

  init(renderer: @escaping Renderer) {
    self.renderer = renderer
  }

  convenience init(maximumSize: Int, colorSpace: CGColorSpace, filter: @escaping Filter) {
    self.init { input, _ in
      await Self.render(input, maximumSize, colorSpace, filter)
    }
  }

  func reset() {
    // A noncooperative filter may still be running. Do not start a second
    // filter or surface its old result after a seek or source change.
    epoch = UUID()
    pending = nil
    latest = nil
    rendered = 0
    superseded = 0
    failures = 0
  }

  func submit(_ pixels: CVPixelBuffer, time: Double) {
    let input = Input(image: CIImage(cvPixelBuffer: pixels), time: time)
    if running {
      if pending != nil { superseded += 1 }
      pending = input
    } else {
      start(input)
    }
  }

  private func start(_ input: Input) {
    running = true
    Task { [weak self, epoch, renderer] in
      let image = await renderer(input.image, input.time)
      guard let self else { return }
      if self.epoch == epoch {
        if let image {
          latest = XVPRenderedPicture(image: image, time: input.time)
          rendered += 1
        } else {
          failures += 1
        }
      }
      running = false
      if let next = pending {
        pending = nil
        start(next)
      }
    }
  }

  @concurrent private static func render(
    _ input: CIImage, _ size: Int, _ colorSpace: CGColorSpace, _ filter: Filter
  ) async
    -> CGImage?
  {
    let extent = input.extent
    guard !extent.isEmpty, !extent.isInfinite else { return nil }
    let scale = min(1, CGFloat(size) / max(extent.width, extent.height))
    let small = input.transformed(by: .init(scaleX: scale, y: scale))
    // Crop even infinite generators and clamping filters to a bounded output.
    let bounds = small.extent.integral
    let result = filter(small).cropped(to: bounds)
    guard !result.extent.isEmpty else { return nil }
    return ThumbnailContext.shared.createCGImage(
      result, from: bounds, format: .RGBA8, colorSpace: colorSpace, deferred: false)
  }
}
