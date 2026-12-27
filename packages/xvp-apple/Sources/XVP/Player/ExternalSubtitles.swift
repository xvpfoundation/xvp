import Foundation

/// Subtitles in a file of their own, next to a film or on a server.
///
/// They can be in SubRip, WebVTT, ASS, TTML or another text format, and have up to 2 MB.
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

/// Subtitles that are no part of the source, such as a file next to a film.
struct ExternalSubtitles {
  let track: MediaTrack
  /// Where they come from, unless the application had them already.
  var file: SubtitleFile?
  /// Nil until somebody wants to read them.
  var timeline: CaptionTimeline?
  var cues: [XVPCue]? {
    get { timeline?.cues }
    set { timeline = newValue.map(CaptionTimeline.init) }
  }

  init(track: MediaTrack, cues: [XVPCue]) {
    self.track = track
    timeline = CaptionTimeline(cues)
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
  func cues(for source: MediaSource) async throws(PlaybackError) -> [XVPCue] {
    let data = try await Loader(source, for: url).file(at: url, limit: 2 << 20)
    guard let cues = try? await XVPCue.parse(data) else {
      throw PlaybackError(.unsupported, "The file has no subtitles that XVP can read.")
    }
    return cues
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
