import Foundation

/// Configuration for the Rust reader. Custom headers are restricted to the initial origin.
/// Progressive mode reads sequentially without retaining the entire response.
public struct XVPOptions: Encodable, Sendable {
  /// What the reader expects of a source.
  public enum Mode: String, Encodable, Sendable {
    /// Find out from the source and the answer of the server.
    case automatic
    /// A file with a fixed length.
    case finite
    /// A stream that goes on. It is read from start to end.
    case live
    /// A file that is read once from start to end. The player cannot seek in it.
    case progressive
  }
  /// What to expect of the source. Anything but ``Mode/automatic`` selects the reader.
  public var mode: Mode = .automatic
  /// Clear live AVC/AAC .ts history. Zero disables capture. Otherwise
  /// choose 256 KiB through 8 MiB for compressed transport payload.
  public var replayBytes = 0
  /// Request interleaved ICY titles on a direct live HTTP(S) MP3 station.
  /// Requires live mode and a server that returns an icy-metaint header.
  public var icyMetadata = false
  /// A second HTTPS origin for matching public DASH resources only.
  /// Requires a query-free MPD with no request headers or bearer renewal.
  public var adaptiveMirrorOrigin: URL?
  /// Live DASH initial and fresh join delay in seconds behind the common edge.
  /// Nil preserves the MPD suggestion. Explicit DVR seeks have priority.
  public var dashJoinDelay: TimeInterval?
  /// Retain the most recent 128 version-one emsg events in clear DASH fragments.
  public var dashEvents = false
  /// Timeout per Rust connection or read, in milliseconds. Values are
  /// limited to 100...15000. The default is six seconds.
  public var requestTimeoutMs: UInt32?
  /// Sent with requests to the origin of the first address. Any header selects the reader.
  public var headers: [String: String] = [:]
  /// DASH video ceiling in bits per second. Zero removes the ceiling.
  public var maximumBitrate: UInt64 = 0
  /// Prefer this DASH bitrate across periods. Zero enables automatic adaptation.
  public var videoBitrate: UInt64 = 0
  /// Preferred manifest language tag. An empty string uses the default audio track.
  public var audioLanguage = ""
  /// Allow up to five seconds of correction in either direction for local files.
  /// Streams and other inputs keep the default 200 ms limit.
  public var allowsExtendedAudioDelay = false

  func audioDelayLimit(for url: URL?) -> TimeInterval {
    allowsExtendedAudioDelay && url?.isFileURL == true && (mode == .automatic || mode == .finite)
      ? 5 : 0.2
  }

  /// PCM correction in seconds. Positive values delay sound. The default limit
  /// is 200 ms in either direction. See ``allowsExtendedAudioDelay``.
  /// A nonzero correction selects the Rust reader.
  public var audioDelay: TimeInterval = 0
  /// Shift finite stereo output by up to one octave in either direction.
  /// Zero bypasses transposition. The output transport controls speed separately.
  public var pitchSemitones: Double = 0
  /// A non-nil equalizer selects the Rust reader.
  public var equalizer: XVPEqualizer?
  /// A stereo mix requires the reader and excludes simultaneous 5.1 output.
  public var audioMix: XVPAudioMix?
  /// Optional picture adjustments. Set before opening a source.
  public var picture: XVPPicture?
  /// Require software decoding of limited-range BT.2020 PQ or HLG in
  /// planar 10-bit 4:2:0 and convert to sRGB before picture controls.
  public var toneMapToSDR = false
  /// Single-rate field interpolation or recovery of aligned 2:3 film.
  /// Top and bottom select the first field. Nil leaves the picture unchanged.
  public enum FieldProcessing: String, Encodable, Sendable {
    /// Keep the top field of each picture, and make the rows between from it.
    case interpolateTop
    /// Keep the bottom field of each picture, and make the rows between from it.
    case interpolateBottom
    /// Put the pictures of a film together again. The top field comes first.
    case filmTop
    /// Put the pictures of a film together again. The bottom field comes first.
    case filmBottom
  }
  /// Requires a finite seekable 8-bit source. Forces software decoding.
  public var fieldProcessing: FieldProcessing?
  /// Camera angle in a finite file. Use a reader video track ID.
  public var videoTrack: Int32?
  /// Reader audio track ID from the active inventory. Leave nil for automatic selection.
  public var audioTrack: Int32?
  /// Replace embedded sound with a second local file on the same timeline.
  /// Durations must match within 50 ms. Audio track IDs refer to this file.
  public var externalAudio: URL?
  /// Demuxer stream index for embedded subtitles. Nil disables them.
  public var subtitleTrack: Int32?
  var secondSubtitle: Int32?
  var secondDelay: TimeInterval?
  /// Read in-band CEA-608 and CEA-708 service changes using the CPU video decoder.
  /// Select a discovered service on the player to show it in the SwiftUI overlay.
  public var broadcastCaptions = false
  /// Decode H.264 and HEVC with VideoToolbox on the Rust path. Subtitles and
  /// picture adjustments are drawn on a copy of each affected picture. Set to
  /// false to decode in software. This option never selects the Rust reader.
  public var hardware = true
  /// Request 5.1 PCM when the source has at least six channels.
  public var surround = false
  var alternateSources: Bool?
  var renewBearer: Bool?
  var dashSeek = false
  var silentLead: [Double]?
  var directFile: Bool?
  var inspect = false
  var playlistOnly = false
  public init() {}

  var requiresReader: Bool {
    mode != .automatic || replayBytes != 0 || icyMetadata || adaptiveMirrorOrigin != nil
      || dashJoinDelay != nil
      || dashEvents
      || pitchSemitones != 0 || audioDelay != 0
      || equalizer != nil || audioMix != nil
      || picture?.isNeutral == false || toneMapToSDR || fieldProcessing != nil
      || externalAudio != nil || !headers.isEmpty || videoTrack != nil || audioTrack != nil
      || subtitleTrack != nil || secondSubtitle != nil || broadcastCaptions
      || surround
      || requestTimeoutMs != nil || videoBitrate != 0 || !audioLanguage.isEmpty
  }

  var json: String {
    guard let data = try? JSONEncoder().encode(self) else { return "" }
    return String(decoding: data, as: UTF8.self)
  }
}

/// Source timestamps survive a live reconnect. Counts reflect renderer submissions.
/// Video readiness comes from the display renderer. Audio audibility depends on the route.
public struct XVPProgress: Sendable {
  /// How many pictures went to the display renderer since the last start or seek.
  public internal(set) var videoFrames = 0
  /// How many PCM buffers went to the audio renderer since the last start or seek.
  public internal(set) var audioBuffers = 0
  /// When the first of these pictures belongs on the screen, in presentation seconds. Nil until
  /// there is one.
  public internal(set) var firstVideoTime: Double?
  /// The source timestamp of the latest picture in seconds. Nil until there is one.
  public internal(set) var videoTimestamp: Double?
  /// The source timestamp of the latest PCM buffer in seconds. Nil until there is one.
  public internal(set) var audioTimestamp: Double?
  /// Timestamp of the latest PCM buffer on the output clock after synchronization.
  public internal(set) var audioPresentationTime: Double?
  /// Enqueued frames with subtitle pixels drawn by the software decoder.
  public internal(set) var compositedFrames = 0
  /// Whether VideoToolbox decoded the latest picture.
  public internal(set) var usesVideoToolbox = false
  /// Channels of the latest PCM buffer. Zero until there is one.
  public internal(set) var outputChannels = 0
  /// The Core Video pixel format of the latest picture. Nil until there is one.
  public internal(set) var pixelFormat: UInt32?
  /// Whether the layer had a picture to show since the last start or seek.
  public internal(set) var displayReady = false
}

/// A transition within one playback generation. A new source or replay
/// starts a new generation. Recovery attempts keep the existing identifier.
public struct XVPPlaybackEvent: Sendable {
  /// How a playback generation ended.
  public enum Outcome: Sendable, Equatable {
    /// Everything was played.
    case ended
    /// The player was closed, or another source took its place.
    case closed
    /// Playback stopped with this error.
    case failed(XVPError)
  }
  /// What happened.
  public enum Kind: Sendable, Equatable {
    /// ``XVPPlayer/state`` changed to this.
    case state(XVPPlayer.State)
    /// Something else decodes now: the reader in place of AVPlayer, or software in place of
    /// VideoToolbox.
    case fallback
    /// The first picture of the reader is ready for the screen.
    case displayReady
    /// The player had to start its output again.
    case outputReset
    /// A seek is done. Both positions are in seconds, and they can differ.
    case seeked(requested: Double, landed: Double)
    /// This generation is over. No other event of it follows.
    case finished(Outcome)
  }
  /// The same for all events of one generation.
  public let generation: UUID
  /// What happened.
  public let kind: Kind
  /// Where the player was, in seconds.
  public let position: Double
  /// ``XVPPlayer/reconnectAttempts`` at that moment.
  public let reconnectAttempts: Int
}

@MainActor final class EventHub {
  private var subscribers: [UUID: AsyncStream<XVPPlaybackEvent>.Continuation] = [:]
  private var generation: UUID?

  func subscribe() -> AsyncStream<XVPPlaybackEvent> {
    let id = UUID()
    let (stream, continuation) = AsyncStream<XVPPlaybackEvent>.makeStream()
    subscribers[id] = continuation
    continuation.onTermination = { [weak self] _ in
      Task { @MainActor in self?.subscribers[id] = nil }
    }
    return stream
  }

  func begin() { generation = UUID() }
  func send(_ kind: XVPPlaybackEvent.Kind, position: Double, attempts: Int) {
    guard let generation else { return }
    let event = XVPPlaybackEvent(
      generation: generation, kind: kind, position: position, reconnectAttempts: attempts)
    for observer in subscribers.values { observer.yield(event) }
    if case .finished = kind { self.generation = nil }
  }

  deinit { for observer in subscribers.values { observer.finish() } }
}
