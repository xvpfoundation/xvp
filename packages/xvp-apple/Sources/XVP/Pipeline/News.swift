import Foundation
import XVPBridge

/// What Rust tells the application.
enum News: Sendable {
  case status(CoreStatus)
  case timeline(CoreTimeline)
  case offer(CoreOffer)
  /// What an output gets from here on: a position in the offer.
  case chosen(Lane, Int)
  /// The captions to show now, in place of all before.
  case cues([XVPCue])
  case secondCues([XVPCue])
  /// The date at position zero, if the service says.
  case date(Date?)
  case metadata(TimedMetadata)
  case sessionData([CoreSessionData])
  case about(CoreAbout)
  case cover(Data)
  case preview(CorePreview?)
  /// The player that shows the breaks of a stream has something to do.
  case second(SecondOrder)
  /// The connection is gone, and only the viewer brings it back.
  case lost
  /// Another reader may be able to play this source. Nothing follows.
  case declined(String)
  /// Nothing follows.
  case failed(CoreFailure)
}

enum CoreStatus: Equatable, Sendable {
  case loading, paused, playing, buffering, ended, failed
  case reconnecting(attempt: Int)

  init(_ status: XVPStatus, attempt: Int) {
    self =
      switch status {
      case .loading: .loading
      case .paused: .paused
      case .playing: .playing
      case .buffering: .buffering
      case .reconnecting: .reconnecting(attempt: attempt)
      case .ended: .ended
      case .failed: .failed
      }
  }
}

/// Where a viewer can go.
struct CoreTimeline: Equatable, Sendable {
  let start, end: MediaTime
  let isLive: Bool
  /// How far from the end a viewer belongs who goes to the live edge.
  let distance: MediaTime

  init(_ window: XVPWindow) {
    start = MediaTime(units: window.start)
    end = MediaTime(units: window.end)
    isLive = window.live != 0
    distance = MediaTime(units: window.distance)
  }
}

/// What a viewer can choose from.
struct CoreOffer: Decodable, Equatable, Sendable {
  struct Quality: Decodable, Equatable, Sendable {
    let bandwidth: UInt64
    let mime, label, language: String
    let description, generated, translated: Bool
    /// The dynamic range by its name in HLS: `SDR`, `HLG` or `PQ`. Empty if unknown.
    let range: String
    let width, height: Int?
    let frameRate: Double?
    let channels: Int?
  }
  struct Subtitle: Decodable, Equatable, Sendable {
    let label, language, codec: String
    let forced, generated, translated: Bool
    /// The name of a service inside the picture, such as CC1.
    let service: String?
  }
  let pictures, sounds: [Quality]
  let subtitles: [Subtitle]
  let twoSubtitles: Bool?
}

/// Something that the service says about the whole stream.
struct CoreSessionData: Decodable, Equatable, Sendable {
  let id, language, value: String
  /// Where the value is instead.
  let file: String?
  /// Whether the file can be anything. It is JSON otherwise.
  let raw: Bool
}

/// What the player has to do that shows the breaks of a stream, such as ads.
enum SecondOrder: Equatable, Sendable {
  struct Ad: Decodable, Equatable, Sendable {
    let id: String
    let index, count: Int
    let skippable, offered: Bool
  }

  /// Open an ad in place of what is there, and answer with its number.
  case open(number: UInt32, address: String)
  /// Show it over the stream. Nil once the break is over, whose last picture stays.
  case show(Ad?)
  case play(Bool)
  /// The stream has its own picture again.
  case close
}

/// What happens in that player.
enum SecondEvent: Equatable, Sendable {
  case ready
  case at(MediaTime)
  case ended(MediaTime)
  case failed
}

extension SecondOrder: Decodable {
  private enum Key: String, CodingKey { case open, show, play, close }
  private struct Open: Decodable {
    let number: UInt32
    let address: String
  }

  init(from decoder: any Decoder) throws {
    let order = try decoder.container(keyedBy: Key.self)
    if order.contains(.open) {
      let open = try order.decode(Open.self, forKey: .open)
      self = .open(number: open.number, address: open.address)
    } else if order.contains(.show) {
      self = .show(try order.decodeIfPresent(Ad.self, forKey: .show))
    } else if order.contains(.play) {
      self = .play(try order.decode(Bool.self, forKey: .play))
    } else {
      _ = try order.decode(Bool.self, forKey: .close)
      self = .close
    }
  }
}

/// What a file says about itself.
struct CoreAbout: Decodable, Equatable, Sendable {
  let tags: [String: String]
  let chapters: [XVPChapter]
}

struct CoreFailure: Codable, Equatable, Sendable {
  /// A stable name: network, http, refused, timeout, unsupported or media. A download also
  /// has live, licence, length, space and storage.
  let code: String
  let message: String
  let status: Int?
}

/// A picture for a moment of the timeline.
enum CorePreview: Sendable {
  struct Cell: Decodable, Equatable, Sendable {
    let column, row, columns, rows: Int

    init?(json: Data) {
      guard let cell = try? JSONDecoder().decode(Self.self, from: json) else { return nil }
      self = cell
    }
  }
  /// How to hold decoded pictures: flip them left to right, then turn them clockwise.
  struct Orientation: Decodable, Equatable, Sendable {
    /// How many quarter turns.
    var turns = 0
    var mirrored = false
  }
  /// One cell of a grid of pictures.
  case image(Data, Cell)
  /// Decode these in order and show the last one.
  case pictures(SampleRun)
}

struct CoreHealth: Equatable, Sendable {
  let buffered: Double
  /// Bits per second that the network carried lately, if known.
  let speed: Double?
  let received, kept: UInt64
  let stalls: Int
  let waited: Duration

  init(_ health: XVPHealth) {
    buffered = MediaTime(units: health.buffered).seconds
    speed = health.speed > 0 ? health.speed : nil
    received = health.received
    kept = health.kept
    stalls = Int(health.stalls)
    waited = .milliseconds(Int64(clamping: health.waited_ms))
  }
}

extension News {
  /// Read an object whose only key names what it is.
  init?(json: Data) {
    guard let news = try? JSONDecoder().decode(Self.self, from: json) else { return nil }
    self = news
  }
}

extension News: Decodable {
  private enum Key: String, CodingKey {
    case offer, chosen, cues, secondCues, date, metadata, sessionData, about
    case second, lost, declined, failed
  }

  private struct Choice: Decodable {
    let lane: UInt32
    let choice: Int
  }

  init(from decoder: any Decoder) throws {
    let news = try decoder.container(keyedBy: Key.self)
    guard let key = news.allKeys.first, news.allKeys.count == 1 else {
      throw DecodingError.dataCorrupted(
        .init(codingPath: news.codingPath, debugDescription: "Expected one kind of news."))
    }
    switch key {
    case .offer: self = .offer(try news.decode(CoreOffer.self, forKey: key))
    case .chosen:
      let choice = try news.decode(Choice.self, forKey: key)
      self = .chosen(choice.lane == XVPLane.picture.rawValue ? .picture : .sound, choice.choice)
    case .secondCues: self = .secondCues(try news.decode([XVPCue].self, forKey: key))
    case .cues: self = .cues(try news.decode([XVPCue].self, forKey: key))
    case .date:
      let seconds = try news.decodeIfPresent(Double.self, forKey: key)
      self = .date(seconds.map(Date.init(timeIntervalSince1970:)))
    case .metadata: self = .metadata(try news.decode(TimedMetadata.self, forKey: key))
    case .sessionData:
      self = .sessionData(try news.decode([CoreSessionData].self, forKey: key))
    case .about: self = .about(try news.decode(CoreAbout.self, forKey: key))
    case .second: self = .second(try news.decode(SecondOrder.self, forKey: key))
    case .lost: self = .lost
    case .declined: self = .declined(try news.decode(String.self, forKey: key))
    case .failed: self = .failed(try news.decode(CoreFailure.self, forKey: key))
    }
  }
}
