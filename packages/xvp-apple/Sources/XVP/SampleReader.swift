import AVFoundation
import XVPBridge

/// Read-only decoded samples, delivered serially outside the main actor.
/// Retaining the associated sample keeps its storage alive.
public enum XVPDecodedSample {
  /// A picture, and whether VideoToolbox decoded it.
  case video(CMSampleBuffer, videoToolbox: Bool)
  /// PCM sound.
  case audio(CMSampleBuffer)
}

/// Evidence for this source, configuration and observed prefix only.
public struct XVPDecodeReport: Sendable {
  /// What the source says about itself.
  public let media: XVPMedia
  /// How many pictures were decoded.
  public let videoFrames: Int
  /// How many of ``videoFrames`` VideoToolbox decoded.
  public let videoToolboxFrames: Int
  /// How many buffers of sound were decoded.
  public let audioBuffers: Int
  /// Whether the source was read to its end. False if the read stopped before.
  public let reachedEnd: Bool
}

extension XVPMedia {
  /// Try to decode one sample from every selected audio and video track
  /// without presenting them. A short or unsupported track can yield zero.
  @concurrent public static func probeDecoding(_ file: URL, options: XVPOptions = .init())
    async throws -> XVPDecodeReport
  {
    try await readFile(file, from: 0, options: options, consume: nil)
  }

  /// Decode a local file with no display or audio renderer. Return false
  /// from the callback to finish early. Throwing aborts the read.
  /// A seek can start with a sample that overlaps the requested position.
  @concurrent public static func decodeSamples(
    _ file: URL, from seconds: TimeInterval = 0, options: XVPOptions = .init(),
    consume: @escaping @Sendable (XVPDecodedSample) throws -> Bool
  ) async throws -> XVPDecodeReport {
    try await readFile(file, from: seconds, options: options) { item in try consume(item) }
  }

  /// Consume each retained file sample serially, suspending before polling
  /// for another one. The receiver owns the sample. Return false to finish
  /// early. Propagate cancellation during long-running operations.
  @concurrent public static func consumeSamples(
    _ file: URL, from seconds: TimeInterval = 0, options: XVPOptions = .init(),
    consume: @escaping @Sendable (sending XVPDecodedSample) async throws -> Bool
  ) async throws -> XVPDecodeReport {
    try await readFile(file, from: seconds, options: options, consume: consume)
  }

  /// Decode a prefix of a clear DASH presentation without creating a player.
  /// The probe stops after the selected tracks yield data or after 256 buffers.
  @concurrent public static func probeDASHDecoding(
    _ manifest: URL, options: XVPOptions = .init()
  ) async throws -> XVPDecodeReport {
    try await readDASH(manifest, limit: 256, options: options, consume: nil)
  }

  /// Consume at most `limit` audio and video buffers combined, starting at
  /// the manifest's join point. The receiver can also return false to stop.
  @concurrent public static func consumeDASHSamples(
    _ manifest: URL, limit: Int, options: XVPOptions = .init(),
    consume: @escaping @Sendable (sending XVPDecodedSample) async throws -> Bool
  ) async throws -> XVPDecodeReport {
    try await readDASH(manifest, limit: limit, options: options, consume: consume)
  }

  private static func readDASH(
    _ manifest: URL, limit: Int, options: XVPOptions,
    consume: (@Sendable (sending XVPDecodedSample) async throws -> Bool)?
  ) async throws -> XVPDecodeReport {
    try Task.checkCancellation()
    guard limit > 0, let host = manifest.host, !host.isEmpty,
      manifest.scheme == "https" || (manifest.scheme == "http" && host == "127.0.0.1"),
      manifest.user == nil, manifest.password == nil, manifest.fragment == nil,
      manifest.query == nil, manifest.path(percentEncoded: true).lowercased().hasSuffix(".mpd"),
      options.mode == .automatic, options.headers.isEmpty, options.externalAudio == nil,
      options.replayBytes == 0, !options.icyMetadata, !options.dashEvents,
      options.adaptiveMirrorOrigin == nil
    else { throw XVPError.invalidSource }
    return try await read(manifest, from: 0, config: options, limit: limit, consume: consume)
  }

  private static func readFile(
    _ file: URL, from seconds: TimeInterval, options: XVPOptions,
    consume: (@Sendable (sending XVPDecodedSample) async throws -> Bool)?
  ) async throws -> XVPDecodeReport {
    try Task.checkCancellation()
    guard file.isFileURL, file.host?.isEmpty != false, file.user == nil, file.password == nil,
      file.query == nil, file.fragment == nil, seconds.isFinite, seconds >= 0,
      !["m3u", "pls", "mpd", "m3u8"].contains(file.pathExtension.lowercased()),
      options.headers.isEmpty, options.mode == .automatic || options.mode == .finite
    else { throw XVPError.invalidSource }
    var config = options
    config.directFile = true
    return try await read(file, from: seconds, config: config, limit: .max, consume: consume)
  }

  private static func read(
    _ source: URL, from seconds: TimeInterval, config: XVPOptions, limit: Int,
    consume: (@Sendable (sending XVPDecodedSample) async throws -> Bool)?
  ) async throws -> XVPDecodeReport {
    let worker = source.absoluteString.withCString { address in
      config.json.withCString { xvp_apple_v1_start(address, seconds, $0) }
    }
    guard worker != 0 else { throw XVPError.invalidSource }
    let report: XVPDecodeReport
    do {
      report = try await sampleLoop(worker, limit: limit, consume: consume)
    } catch {
      try await stopReading(worker)
      try Task.checkCancellation()
      throw error
    }
    try await stopReading(worker)
    try Task.checkCancellation()
    return report
  }

  private static func stopReading(_ worker: UInt64) async throws {
    xvp_apple_v1_stop(worker)
    guard xvp_apple_v1_finished(worker) == 0 else { return }
    // A caller cancelling a scan still needs to know when source access ends.
    try await Task.detached {
      let deadline = ContinuousClock.now + .seconds(3)
      while xvp_apple_v1_finished(worker) == 0 {
        guard ContinuousClock.now < deadline else { throw XVPError.timedOut }
        try await Task.sleep(for: .milliseconds(5))
      }
    }.value
  }

  private static func sampleLoop(
    _ worker: UInt64, limit: Int,
    consume: (@Sendable (sending XVPDecodedSample) async throws -> Bool)?
  ) async throws -> XVPDecodeReport {
    var media: XVPMedia?
    var video = 0
    var hardware = 0
    var audio = 0
    var needsVideo = false
    var needsAudio = false
    func report(_ end: Bool) throws -> XVPDecodeReport {
      guard let media else { throw XVPError.invalidSource }
      return XVPDecodeReport(
        media: media, videoFrames: video,
        videoToolboxFrames: hardware, audioBuffers: audio, reachedEnd: end)
    }
    var deadline = ContinuousClock.now + .seconds(15)
    while ContinuousClock.now < deadline {
      try Task.checkCancellation()
      switch try readOne(xvp_apple_v1_poll(worker)) {
      case .media(let inventory):
        media = inventory
        needsVideo = inventory.tracks.contains { $0.selected && $0.kind == .video }
        needsAudio = inventory.tracks.contains { $0.selected && $0.kind == .audio }
      case .sample(let value):
        switch value {
        case .audio: audio += 1
        case .video(_, let accelerated):
          video += 1
          if accelerated { hardware += 1 }
        }
        if let consume {
          let more = try await consume(value)
          try Task.checkCancellation()
          if !more || audio + video >= limit { return try report(false) }
        } else if (!needsVideo || video > 0) && (!needsAudio || audio > 0)
          || audio + video >= 256
        {
          return try report(false)
        }
        deadline = ContinuousClock.now + .seconds(15)
      case .pending: try await Task.sleep(for: .milliseconds(2))
      case .skip: continue
      case .ended: return try report(true)
      }
    }
    throw XVPError.timedOut
  }

  private enum ReadResult {
    case media(XVPMedia)
    case sample(XVPDecodedSample)
    case pending, skip, ended
  }

  // The C reader transfers one retained sample. Consume the entire poll
  // result once so no pointer or buffer alias survives the handoff.
  private static func readOne(_ event: sending XVPOutput) throws -> sending ReadResult {
    if event.kind == .metadata && event.code == 0 {
      return .media(try decodePayload(XVPMedia.self, event.link))
    }
    if let link = event.link { xvp_apple_v1_free_link(link) }
    if let raw = event.sample {
      let sample = Unmanaged<CMSampleBuffer>.fromOpaque(raw).takeRetainedValue()
      switch event.kind {
      case .audio: return .sample(.audio(sample))
      case .video: return .sample(.video(sample, videoToolbox: event.code == 2 || event.code == 4))
      default: throw XVPError.invalidSource
      }
    }
    switch event.kind {
    case .pending: return .pending
    case .caption: return .skip
    case .ended: return .ended
    case .error: throw XVPError.playbackFailed(code: Int(event.code))
    default: throw XVPError.invalidSource
    }
  }
}
