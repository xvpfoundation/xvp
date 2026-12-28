import CoreGraphics
import Foundation

/// A quality of the picture, a language of the sound, or subtitles.
public struct MediaTrack: Identifiable, Hashable, Sendable {
  /// What a track carries.
  public enum Kind: Sendable, Hashable {
    /// The picture.
    case video
    /// The sound.
    case audio
    /// Text or images to read along.
    case subtitles
  }

  /// How bright and how colorful a picture can be.
  public enum DynamicRange: Sendable, Hashable {
    /// SDR, which every screen can show.
    case standard
    /// HDR with the curve HLG, which is common in broadcasts.
    case hlg
    /// HDR with the curve PQ, as in HDR10.
    case pq
  }

  /// Tells a track from every other one of the same source.
  public struct ID: Hashable, Sendable {
    let kind: Kind
    let index: Int
  }

  /// For choosing the track. It means nothing to another source.
  public let id: ID
  /// A name from the source, such as `1080p` or `Director's commentary`. It can be empty.
  public internal(set) var label = ""
  /// A BCP 47 tag, or empty if the source does not say. A file that says `spa` means `es`.
  public internal(set) var language = "" {
    didSet { language = Self.tag(language) }
  }
  /// The codecs as a MIME type or as a short name. It can be empty.
  public internal(set) var codec = ""
  /// Bits per second: the most that a stream needs, or the average of a file. Nil if the
  /// source does not say.
  public internal(set) var bitrate: Int?
  /// Size of the picture in pixels, upright as a viewer sees it. Nil if the source does not
  /// say.
  public internal(set) var size: CGSize?
  /// Pictures per second on average, if the source says.
  public internal(set) var frameRate: Double?
  /// Nil if the source does not say.
  public internal(set) var dynamicRange: DynamicRange?
  /// How many channels the sound has, if the source says.
  public internal(set) var channels: Int?
  /// The sound tells what happens in the picture, for people who do not see it.
  public internal(set) var describesVideo = false
  /// Subtitles for everybody, such as the words of an alien.
  public internal(set) var isForced = false

  /// A machine made this track, such as a voice that nobody spoke, as the source says.
  public internal(set) var isMachineGenerated = false
  /// Translated from the language of the film, as the source says.
  public internal(set) var isTranslation = false

  /// Whether the picture carries these subtitles, as on television. Those also say what can be
  /// heard.
  var isInsidePicture = false

  /// Whether this is picture, sound or subtitles.
  public var kind: Kind { id.kind }

  /// The initializers of the routes need this themselves, because nothing observes a
  /// property there.
  static func tag(_ text: String) -> String {
    let tag = text.isEmpty ? "" : Locale.identifier(.bcp47, from: text)
    return ["und", "mul", "zxx"].contains(tag) ? "" : tag
  }

  /// A name to show in a menu.
  public var name: String { name(in: .current) }

  func name(in locale: Locale) -> String {
    func noted(_ name: String) -> String {
      let labels = MenuLabels(locale)
      let notes = [
        isMachineGenerated ? labels.generated : nil, isTranslation ? labels.translation : nil,
      ]
      let new = notes.compactMap(\.self).filter { !name.localizedCaseInsensitiveContains($0) }
      let list = new.formatted(.list(type: .and, width: .narrow).locale(locale))
      return new.isEmpty ? name : "\(name) (\(list))"
    }
    if !label.isEmpty { return noted(label) }
    if !language.isEmpty, let name = locale.localizedString(forIdentifier: language) {
      return noted(
        describesVideo ? String(format: PlaybackStrings(locale)("menu.described"), name) : name)
    }
    if let size { return "\(Int(size.height))p" }
    let number = (id.index + 1).formatted(.number.locale(locale))
    return noted(String(format: PlaybackStrings(locale)("menu.track"), number))
  }
}

/// Where a viewer can go.
public struct MediaTimeline: Sendable, Equatable {
  /// Every position that can be shown, in seconds. A live stream moves on.
  public let seekableRange: ClosedRange<TimeInterval>
  /// Whether more will follow at the end.
  public let isLive: Bool
  /// How far behind the end a live stream is watched, so that it does not run dry.
  public let liveDistance: TimeInterval
  /// The date at position zero, if the source says.
  public internal(set) var startDate: Date?

  /// Nil while it is live.
  public var duration: TimeInterval? { isLive ? nil : seekableRange.upperBound }

  /// The date of a position, if the source says.
  public func date(at time: TimeInterval) -> Date? { startDate?.addingTimeInterval(time) }

  /// Where a viewer belongs who watches live.
  public var liveEdge: TimeInterval {
    max(seekableRange.upperBound - liveDistance, seekableRange.lowerBound)
  }
}

/// What a source says about itself. Treat texts and images as untrusted.
public struct MediaInfo: Sendable, Equatable {
  /// Descriptive fields such as `title`, `artist` and `album`.
  public internal(set) var tags: [String: String] = [:]
  /// Named parts of the source. Empty if it has none.
  public internal(set) var chapters: [Chapter] = []
  /// A cover as JPEG or PNG.
  public internal(set) var artwork: Data?
  /// What an HLS service says about the whole stream, before anything can play. Only the route
  /// `.engine` tells.
  public internal(set) var sessionData: [SessionData] = []

  /// The `title` of ``tags``. Nil if the source does not say.
  public var title: String? { tags["title"] }

  /// The chapter that a position is in.
  public func chapter(at time: TimeInterval) -> Chapter? {
    chapters.last { $0.start <= time && time < $0.end }
  }
}

/// Something that an HLS service says about the whole stream with `EXT-X-SESSION-DATA`, such as
/// the title in one language. Do not trust any of it.
public struct SessionData: Sendable, Equatable {
  /// What the service says, or where to find it.
  public enum Content: Sendable, Equatable {
    /// The value itself.
    case text(String)
    /// JSON is at this address. The player never loads it.
    case json(URL)
    /// Anything can be at this address. The player never loads it.
    case file(URL)
  }

  /// A name like `com.example.movie.title`.
  public let id: String
  /// A BCP 47 tag, or empty if the service does not say.
  public let language: String
  /// What the service says, or where to find it.
  public let content: Content
}

/// Something that a stream says about a moment, such as where an ad begins: an event of a DASH
/// manifest or a date range of an HLS playlist. Do not trust any of it.
public struct TimedMetadata: Decodable, Sendable, Equatable {
  /// A position on the timeline of the player.
  public let start: TimeInterval
  /// Length in seconds. Nil if the stream does not say.
  public let duration: TimeInterval?
  /// What kind of data it is, such as `urn:scte:scte35:2014:xml+bin`. For a date range, it is
  /// `EXT-X-DATERANGE`.
  public let scheme: String
  /// What the scheme says that it means. For a date range, it is the class.
  public let value: String
  /// Tells it from the others of its scheme.
  public let id: String
  /// The attributes of a date range.
  public let attributes: [String: String]
  /// The message of an event as it is, or empty.
  public let data: Data
  /// A title in the data, if there is one.
  public let title: String?
}
