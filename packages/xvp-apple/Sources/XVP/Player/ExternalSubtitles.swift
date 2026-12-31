import Foundation
import XVPBridge

/// Subtitles in a file of their own, next to a film or on a server.
///
/// Text files such as SubRip, WebVTT, ASS and TTML can have up to 2 MiB.
/// Blu-ray picture subtitles (.sup) can have up to 32 MiB.
public struct SubtitleFile: Sendable, Hashable {
  /// Where the file is, on this device or on a server.
  public var url: URL
  /// A BCP 47 tag. Without one, nobody can tell whether a viewer wants them.
  public var language: String
  /// A name for the menu. If it is empty, the menu shows the language, or else the name of the
  /// file.
  public var label: String
  /// For everybody, such as the words of an alien.
  public var isForced: Bool

  public init(_ url: URL, language: String = "", label: String = "", isForced: Bool = false) {
    self.url = url
    self.language = language
    self.label = label
    self.isForced = isForced
  }
}

/// Rust owns the index and serializes access to its current picture.
final class DiscSubtitles: @unchecked Sendable {
  let track: OpaquePointer
  let codec: String

  init?(_ data: Data, codec: String = "hdmv_pgs_subtitle") {
    let result = data.withUnsafeBytes { bytes in
      xvp_apple_v1_sup_open(bytes.bindMemory(to: UInt8.self).baseAddress, UInt(bytes.count))
    }
    guard let result else { return nil }
    track = result
    self.codec = codec
  }

  init?(first: DiscSubtitles?, second: DiscSubtitles, delay: Double) {
    let pair = withExtendedLifetime((first, second)) {
      xvp_apple_v1_sup_pair(first?.track, second.track, delay)
    }
    guard let pair else { return nil }
    track = pair
    codec = second.codec
  }

  deinit { xvp_apple_v1_sup_close(track) }
}

enum SubtitleDocument: Sendable {
  case text(CaptionTimeline)
  case pictures(DiscSubtitles)

  @concurrent static func read(_ data: Data, duration: TimeInterval? = nil)
    async throws(PlaybackError) -> Self
  {
    if data.starts(with: [0x50, 0x47]),
      data.dropFirst(10).first == 0x16 || data.prefix(10).contains(0)
    {
      guard let pictures = DiscSubtitles(data) else {
        throw PlaybackError(.unsupported, "The file has no subtitles that XVP can read.")
      }
      return .pictures(pictures)
    }
    if data.count <= 2 << 20, data.range(of: Data("image/png".utf8)) != nil,
      let images = DiscSubtitles(data, codec: "ttml")
    {
      return .pictures(images)
    }
    do { return .text(CaptionTimeline(try await XVPCue.parse(data, duration: duration))) } catch {
      throw PlaybackError(error)
    }
  }
}

/// Subtitles in a file of their own, such as a file next to a film.
struct ExternalSubtitles {
  var track: MediaTrack
  var file: SubtitleFile?
  var document: SubtitleDocument?
  var timeline: CaptionTimeline? {
    guard case .text(let timeline) = document else { return nil }
    return timeline
  }
  var pictures: DiscSubtitles? {
    guard case .pictures(let pictures) = document else { return nil }
    return pictures
  }
  var cues: [XVPCue]? { timeline?.cues }

  init(track: MediaTrack, document: SubtitleDocument) {
    self.track = track
    self.document = document
    if let pictures { self.track.codec = pictures.codec }
  }

  init(_ file: SubtitleFile, number: Int) {
    var track = MediaTrack(id: .external(number))
    track.language = file.language
    track.label =
      file.label.isEmpty && track.language.isEmpty
      ? file.url.deletingPathExtension().lastPathComponent : file.label
    track.isForced = file.isForced
    self.track = track
    self.file = file
  }

  static func all(of source: MediaSource) -> [Self] {
    source.subtitles.enumerated().map { Self($1, number: $0) }
  }
}

extension MediaTrack.ID {
  /// Far beyond what any source has.
  static func external(_ number: Int) -> Self {
    Self(kind: .subtitles, index: 1_000_000 + number)
  }
  var isExternal: Bool { index >= 1_000_000 }
}

extension [XVPCue] {
  /// The ones to show at a position.
  func active(at time: TimeInterval) -> [XVPCue] {
    filter { $0.start <= time && time < $0.end }
  }
}

extension SubtitleFile {
  /// Get them in the way in which the requests of the source are made.
  func read(for source: MediaSource, duration: TimeInterval? = nil) async throws(PlaybackError)
    -> SubtitleDocument
  {
    let limit = url.pathExtension.lowercased() == "sup" ? 32 << 20 : 2 << 20
    let data = try await Loader(source, for: url).file(at: url, limit: limit)
    guard let document = try? await SubtitleDocument.read(data, duration: duration) else {
      throw PlaybackError(.unsupported, "The file has no subtitles that XVP can read.")
    }
    return document
  }
}

extension Loader {
  /// All of a small file.
  fileprivate func file(at url: URL, limit: Int) async throws(PlaybackError) -> Data {
    let fetch = Fetch(
      id: 0, address: url.absoluteString, range: nil, reason: .text, isHeaderOnly: false,
      isFresh: false, isAnonymous: false, patience: .seconds(15))
    let (progress, continuation) = AsyncStream<Progressed>.makeStream()
    let download = start(fetch) { continuation.yield($0) }
    defer { download.cancel() }
    var data = Data()
    for await step in progress {
      switch step {
      case .responded(let answer) where answer.status == 404 && url.isFileURL:
        throw PlaybackError(.missing, "The file is not there.")
      case .responded(let answer) where !(200...299).contains(answer.status):
        throw PlaybackError(.refused(status: answer.status), "The server has no subtitles here.")
      case .responded: break
      case .received(let part):
        data.append(part)
        guard data.count <= limit else {
          throw PlaybackError(.unsupported, "The file is too long for subtitles.")
        }
      case .finished: return data
      case .broke(.timeout, _): throw PlaybackError(.timedOut, "The subtitles took too long.")
      case .broke(.refused, let text):
        throw PlaybackError(.invalidSource, text ?? "The address is not allowed.")
      case .broke: throw PlaybackError(.network, "The subtitles did not arrive.")
      }
    }
    throw .cancelled
  }
}
