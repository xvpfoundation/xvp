import AVFoundation
import CoreImage
import XVPBridge

#if os(macOS)
  import VideoToolbox
#endif

/// Track identifiers belong to one media inventory and track kind.
public struct XVPTrack: Decodable, Sendable, Identifiable, Equatable {
  /// What a track carries.
  public enum Kind: String, Decodable, Sendable {
    /// The picture.
    case video
    /// The sound.
    case audio
    /// Text or images to read along.
    case subtitle
  }
  /// For ``XVPPlayer/select(_:id:)``. Another ``kind`` can have the same number.
  public let id: Int32
  /// Whether this is picture, sound or subtitles.
  public let kind: Kind
  /// The short name of the codec, such as `h264`. Empty if it is not known, and always for AVPlayer.
  public let codec: String
  /// The language as the source writes it. Empty if it is not known.
  public let language: String
  /// The name that the source gives the track. Empty if it has none.
  public let title: String
  /// Width of an upright picture in pixels. Zero without a picture, and always for AVPlayer.
  public let width: Int
  /// Height of an upright picture in pixels. Zero without a picture, and always for AVPlayer.
  public let height: Int
  /// The number of audio channels. Zero without sound, and always for AVPlayer.
  public let channels: Int
  /// Samples of sound per second. Zero without sound, and always for AVPlayer.
  public let sampleRate: Int
  /// Whether the track plays now.
  public let selected: Bool
  /// Whether the source marks the track as the default.
  public let isDefault: Bool
  /// Whether the track has only the subtitles that everybody needs.
  public let forced: Bool
  /// True for audio marked as describing the picture. Older inventories
  /// may omit the field. An unmarked track can still contain narration.
  public let describesVideo: Bool?
}

/// Chapter boundaries in seconds on the presentation timeline.
public struct XVPChapter: Decodable, Sendable, Equatable {
  /// The name of the chapter. It can be empty.
  public let title: String
  /// Where the chapter begins, in seconds.
  public let start: Double
  /// Where the chapter is over, in seconds.
  public let end: Double
}

/// Untrusted, in-band metadata from a clear DASH fragment. Start is in
/// presentation seconds. Never use scheme, value or data as a request URL.
public struct XVPTimedEvent: Decodable, Equatable, Sendable {
  /// When the event begins, in presentation seconds.
  public let start: TimeInterval
  /// Length in seconds. Nil if the stream does not say.
  public let duration: TimeInterval?
  /// What kind of event it is.
  public let scheme: String
  /// What the event says, in the terms of its ``scheme``.
  public let value: String
  /// The number of the event in the stream.
  public let id: UInt32
  /// The message as it is in the stream.
  public let data: Data
  /// A plain UTF-8 title from an ID3v2.4 TIT2 frame when available.
  public let title: String?
}

/// The active DASH period. The current representation follows the decoder
/// and can lead the displayed picture by the renderer queue duration.
public struct XVPDASH: Decodable, Sendable, Equatable {
  /// One quality of the picture.
  public struct Level: Decodable, Sendable, Equatable {
    /// The height, such as `720p`. If the manifest has none, the language or the name of the
    /// representation. It can be empty.
    public let label: String
    /// Bits per second, as the manifest says.
    public let bitrate: UInt64
  }
  /// The qualities to choose from with ``XVPPlayer/selectDASH(videoBitrate:audioLanguage:)``.
  public let levels: [Level]
  /// The ``Level/bitrate`` of the current representation.
  public let videoBitrate: UInt64
  /// The languages of the sound, as the manifest writes them.
  public let audioLanguages: [String]
  /// The language that plays. Empty if the manifest does not say.
  public let audioLanguage: String
  /// How often a lower quality took the place of a segment that did not load. It starts again with
  /// another period or live window.
  public let recoveries: Int
  /// Validated mirror responses on this reader, including prefetch.
  public let mirroredResources: Int?
  let windowStart, windowEnd: Double?

  /// The most recently loaded DVR window on the MPD presentation clock.
  public var seekableRange: ClosedRange<Double>? {
    guard let windowStart, let windowEnd, windowStart < windowEnd else { return nil }
    return windowStart...windowEnd
  }
}

/// A compressed cover from the container. Treat its contents as untrusted.
/// The reader checks size and framing. Image decoding can still fail.
public struct XVPArtwork: Decodable, Sendable, Equatable {
  /// `image/jpeg` or `image/png`.
  public let mimeType: String
  /// The bytes of the image file.
  public let data: Data
}

/// Metadata available from the active reader. Native inventories expose
/// selectable audio and subtitle options, while the Rust reader also reports video.
public struct XVPMedia: Decodable, Sendable, Equatable {
  /// Everything to choose from. Identifiers belong to this inventory.
  public let tracks: [XVPTrack]
  /// The chapters of a file. AVPlayer tells none.
  public let chapters: [XVPChapter]
  /// Length in seconds. Nil if it is not known.
  public let duration: Double?
  /// Whether the source is a live stream.
  public let live: Bool
  /// What the DASH manifest offers. Nil for any other source.
  public internal(set) var dash: XVPDASH?
  /// Descriptive container tags as untrusted plain text. No arbitrary metadata keys.
  public internal(set) var tags: [String: String]?
  /// Only explicit reader inspection copies the compressed JPEG or PNG.
  public internal(set) var artwork: XVPArtwork?

  /// Read a demuxer inventory without starting an output or changing playback.
  @concurrent public static func inspect(_ url: URL, options: XVPOptions = .init()) async throws
    -> Self
  {
    try Task.checkCancellation()
    if url.pathExtension.lowercased() == "m3u8" && !options.requiresReader {
      return try await native(AVURLAsset(url: url))
    }
    return try await probe(url, options: options) { resolved in
      try await native(AVURLAsset(url: resolved))
    }
  }

  static func probe<T: Decodable & Sendable>(
    _ url: URL, options: XVPOptions, nativeResult: (URL) async throws -> T
  ) async throws -> T {
    try Task.checkCancellation()
    let id = try inspector(of: url, options: options)
    defer { xvp_apple_v1_stop(id) }
    return try await answer(of: id, nativeResult: nativeResult)
  }

  /// Start a worker that only reads what a source says about itself.
  private static func inspector(of url: URL, options: XVPOptions) throws -> UInt64 {
    var settings = options
    settings.inspect = true
    let id = url.absoluteString.withCString { address in
      settings.json.withCString { xvp_apple_v1_start(address, 0, $0) }
    }
    guard id != 0 else { throw XVPError.invalidSource }
    return id
  }

  /// The cover of a file. This comes back once nothing reads the file any more, also if the
  /// task is cancelled.
  @concurrent static func cover(of film: URL) async -> XVPArtwork? {
    guard !Task.isCancelled, let id = try? inspector(of: film, options: .init()) else {
      return nil
    }
    let media: Self? = try? await answer(of: id) { _ in throw XVPError.invalidSource }
    xvp_apple_v1_stop(id)
    while xvp_apple_v1_finished(id) == 0 {
      // In a task that is cancelled, a sleep of its own would end at once.
      await Task { try? await Task.sleep(for: .milliseconds(5)) }.value
    }
    return media?.artwork
  }

  private static func answer<T: Decodable & Sendable>(
    of id: UInt64, nativeResult: (URL) async throws -> T
  ) async throws -> T {
    let deadline = ContinuousClock.now + .seconds(20)
    while ContinuousClock.now < deadline {
      try Task.checkCancellation()
      let event = xvp_apple_v1_poll(id)
      switch event.kind {
      case .metadata: return try decodePayload(T.self, event.link)
      case .pending: try await Task.sleep(for: .milliseconds(10))
      case .native:
        guard let link = event.link else { throw XVPError.invalidSource }
        let address = String(cString: link)
        xvp_apple_v1_free_link(link)
        guard let resolved = URL(string: address) else { throw XVPError.invalidSource }
        return try await nativeResult(resolved)
      case .error: throw XVPError.playbackFailed(code: Int(event.code))
      default:
        if let sample = event.sample { Unmanaged<CMSampleBuffer>.fromOpaque(sample).release() }
        if let link = event.link { xvp_apple_v1_free_link(link) }
        throw XVPError.invalidSource
      }
    }
    throw XVPError.timedOut
  }

  @MainActor static func native(_ asset: AVAsset, item: AVPlayerItem? = nil) async throws -> Self {
    let duration = try await asset.load(.duration)
    var tracks: [XVPTrack] = []
    let audio = try await asset.loadMediaSelectionGroup(for: .audible)
    let subtitles = try await asset.loadMediaSelectionGroup(for: .legible)
    try Task.checkCancellation()
    // Take both selections in the same main-actor turn after loading the
    // groups. A remote command can change either track during an await.
    let selection = item?.currentMediaSelection
    for (candidate, kind) in [(audio, XVPTrack.Kind.audio), (subtitles, .subtitle)] {
      guard let group = candidate else { continue }
      let selected =
        selection == nil
        ? group.defaultOption : selection?.selectedMediaOption(in: group)
      for (index, option) in group.options.enumerated() {
        tracks.append(
          XVPTrack(
            id: Int32(index), kind: kind, codec: "", language: option.extendedLanguageTag ?? "",
            title: option.displayName, width: 0, height: 0, channels: 0, sampleRate: 0,
            selected: option == selected, isDefault: option == group.defaultOption,
            forced: option.hasMediaCharacteristic(.containsOnlyForcedSubtitles),
            describesVideo: kind == .audio
              && option.hasMediaCharacteristic(.describesVideoForAccessibility)))
      }
    }
    return Self(
      tracks: tracks, chapters: [], duration: duration.seconds.isFinite ? duration.seconds : nil,
      live: duration.isIndefinite)
  }
}

func decodePayload<T: Decodable>(_ type: T.Type, _ link: UnsafeMutablePointer<CChar>?) throws -> T {
  guard let link else { throw XVPError.invalidSource }
  defer { xvp_apple_v1_free_link(link) }
  return try JSONDecoder().decode(type, from: Data(bytes: link, count: strlen(link)))
}

/// A folder of pictures must leave workers for playback and seeking. Cancel a request
/// while it waits so scrolling past a film never opens it.
private actor LocalThumbnails {
  static let shared = LocalThumbnails()

  private var available = 2
  private var waiting: [(id: UUID, turn: CheckedContinuation<Void, any Error>)] = []

  func make(_ decode: @Sendable () async throws -> CGImage) async throws -> CGImage {
    if available > 0 {
      available -= 1
    } else {
      let id = UUID()
      try await withTaskCancellationHandler {
        try await withCheckedThrowingContinuation { (turn: CheckedContinuation<Void, any Error>) in
          if Task.isCancelled {
            turn.resume(throwing: CancellationError())
          } else {
            waiting.append((id, turn))
          }
        }
      } onCancel: {
        Task { await self.cancel(id) }
      }
    }
    defer {
      if waiting.isEmpty { available += 1 } else { waiting.removeFirst().turn.resume() }
    }
    try Task.checkCancellation()
    return try await decode()
  }

  private func cancel(_ id: UUID) {
    guard let index = waiting.firstIndex(where: { $0.id == id }) else { return }
    waiting.remove(at: index).turn.resume(throwing: CancellationError())
  }
}

extension XVPMedia {
  /// Generate a thumbnail on a separate decoder without seeking the active session.
  @concurrent public static func thumbnail(
    _ url: URL, at seconds: Double, maximumSize: Int = 512,
    options: XVPOptions = .init()
  ) async throws -> CGImage {
    guard seconds.isFinite, seconds >= 0, (1...4096).contains(maximumSize) else {
      throw XVPError.invalidSource
    }
    try Task.checkCancellation()
    @Sendable func decode() async throws -> CGImage {
      let worker = url.absoluteString.withCString { address in
        options.json.withCString { xvp_apple_v1_start(address, seconds, $0) }
      }
      guard worker != 0 else { throw XVPError.invalidSource }
      guard url.isFileURL else {
        defer { xvp_apple_v1_stop(worker) }
        return try await thumbnail(worker: worker, maximumSize: maximumSize)
      }
      // A stopped decoder still occupies a native slot until its thread exits.
      let result: Result<CGImage, any Error>
      do {
        result = .success(try await thumbnail(worker: worker, maximumSize: maximumSize))
      } catch {
        result = .failure(error)
      }
      try await stopReading(worker)
      try Task.checkCancellation()
      return try result.get()
    }
    if url.isFileURL { return try await LocalThumbnails.shared.make(decode) }
    return try await decode()
  }

  @concurrent static func thumbnail(worker: UInt64, maximumSize: Int) async throws -> CGImage {
    let deadline = ContinuousClock.now + .seconds(20)
    while ContinuousClock.now < deadline {
      try Task.checkCancellation()
      let event = xvp_apple_v1_poll(worker)
      if let link = event.link { xvp_apple_v1_free_link(link) }
      if let sample = event.sample {
        let buffer = Unmanaged<CMSampleBuffer>.fromOpaque(sample).takeRetainedValue()
        guard let image = buffer.imageBuffer else { continue }
        guard
          let cg = await ThumbnailContext.render(
            CIImage(cvPixelBuffer: image), maximumSize: maximumSize)
        else { throw XVPError.invalidSource }
        try Task.checkCancellation()
        return cg
      }
      switch event.kind {
      case .pending: try await Task.sleep(for: .milliseconds(8))
      case .metadata, .caption: continue
      default: throw XVPError.playbackFailed(code: Int(event.code))
      }
    }
    throw XVPError.timedOut
  }
}

extension CVPixelBuffer {
  /// How wide a pixel is for its height. Films from discs and tapes store a narrower or a
  /// wider picture than they show.
  var pixelShape: CGFloat {
    guard let format = try? CMVideoFormatDescription(imageBuffer: self) else { return 1 }
    let shown = format.presentationDimensions(usePixelAspectRatio: true, useCleanAperture: false)
    let width = CGFloat(CVPixelBufferGetWidth(self))
    return shown.width > 0 && width > 0 ? shown.width / width : 1
  }
}

enum ThumbnailContext {
  @concurrent static func render(_ image: CIImage, maximumSize: Int) async -> CGImage? {
    let shape = image.pixelBuffer?.pixelShape ?? 1
    let longest = max(image.extent.width * shape, image.extent.height)
    let factor = min(1, CGFloat(maximumSize) / longest)
    #if os(macOS)
      if shape == 1, let pixels = image.pixelBuffer,
        let copy = smallPreview(pixels, factor: factor)
      {
        return copy
      }
    #endif
    let scaled = image.transformed(by: .init(scaleX: factor * shape, y: factor))
    return shared.createCGImage(scaled, from: scaled.extent.integral)
  }

  #if os(macOS)
    // Keep small, untagged SDR previews off the GPU. Draw into independent
    // storage because VideoToolbox may retain a decoder surface in its image.
    private static func smallPreview(_ pixels: CVPixelBuffer, factor: CGFloat) -> CGImage? {
      let width = CVPixelBufferGetWidth(pixels)
      let height = CVPixelBufferGetHeight(pixels)
      guard width <= 640, height <= 640,
        CVPixelBufferGetPixelFormatType(pixels) == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        CVBufferCopyAttachment(pixels, kCVImageBufferTransferFunctionKey, nil) == nil,
        CVBufferCopyAttachment(pixels, kCVImageBufferColorPrimariesKey, nil) == nil
      else { return nil }
      var image: CGImage?
      guard VTCreateCGImageFromCVPixelBuffer(pixels, options: nil, imageOut: &image) == noErr,
        let image, image.width == width, image.height == height,
        let space = CGColorSpace(name: CGColorSpace.sRGB),
        let context = CGContext(
          data: nil, width: Int(ceil(CGFloat(width) * factor)),
          height: Int(ceil(CGFloat(height) * factor)), bitsPerComponent: 8,
          bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
      else { return nil }
      context.interpolationQuality = .high
      context.draw(image, in: CGRect(x: 0, y: 0, width: context.width, height: context.height))
      return context.makeImage()
    }
  #endif

  static let shared = CIContext(options: [.cacheIntermediates: false])
}
