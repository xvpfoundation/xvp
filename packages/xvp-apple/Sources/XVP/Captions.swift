import Foundation
import XVPBridge

/// A timed text cue in presentation seconds. The end time is exclusive.
public struct XVPCue: Decodable, Sendable, Equatable {
  /// When the cue appears, in seconds on the presentation timeline.
  public let start: Double
  /// When the cue is gone, in seconds on the presentation timeline.
  public let end: Double
  /// Plain text. It can have several lines.
  public let text: String
  /// A point in the video and the matching point in the cue, in 0...1.
  public struct Placement: Decodable, Sendable, Equatable {
    /// The point in the video, from its left edge.
    public let x: Double
    /// The point in the video, from its top edge.
    public let y: Double
    /// The point of the cue that lies on ``x``, from its left edge.
    public let anchorX: Double
    /// The point of the cue that lies on ``y``, from its top edge.
    public let anchorY: Double
    /// How much of the video the cue takes, from 0 to 1: of its width, or of its height for
    /// vertical text. Nil if the cue does not say.
    public let size: Double?
    /// The line of WebVTT that the cue is in. Zero is the first one, at the top for horizontal
    /// text, and -1 is the last one. Nil if the cue is not placed by lines.
    public let line: Int?
    /// How the lines of text are aligned: 0 for the left, 0.5 for the center and 1 for the right.
    /// For vertical text, 0 is the top and 1 is the bottom.
    public let align: Double
    /// WebVTT start and end follow the direction of each line separately.
    let alignsToStart: Bool?
    /// How the lines of text run.
    public enum Direction: Int32, Decodable, Sendable {
      /// Vertical text. Each new line is to the left of the last one.
      case left = -1
      /// Horizontal text.
      case horizontal = 0
      /// Vertical text. Each new line is to the right of the last one.
      case right = 1
    }
    /// How the lines of this cue run.
    public let direction: Direction
    /// A box of WebVTT that several cues can share.
    public struct Region: Decodable, Sendable, Equatable {
      /// Tells the regions of one file apart.
      public let index: Int
      /// Height of the box in lines of text, up to 32.
      public let lines: Int
      /// Whether a new line moves the older ones up.
      public let scrollUp: Bool
    }
    /// The box that the cue is in. Nil if it has a place of its own.
    public let region: Region?

    /// A place says nothing about its text, so the lines run from left to right.
    public init(from decoder: Decoder) throws {
      self.init(try Record(from: decoder), beginsOnTheRight: false)
    }

    /// The start of a line is on the right in Arabic and Hebrew. Here it gets a left and a right.
    fileprivate init(_ record: Record, beginsOnTheRight: Bool) {
      let mirrorsLines = beginsOnTheRight && record.physical == false
      let mirrorsAnchor = mirrorsLines && record.logicalAnchor == true
      let align = record.align ?? 0.5
      direction = record.direction ?? .horizontal
      let isHorizontal = direction == .horizontal
      x = record.x
      y = record.y
      anchorX = mirrorsAnchor && isHorizontal ? 1 - record.anchorX : record.anchorX
      anchorY = mirrorsAnchor && !isHorizontal ? 1 - record.anchorY : record.anchorY
      size = record.size
      line = record.line
      self.align = mirrorsLines ? 1 - align : align
      alignsToStart = record.physical == false && align != 0.5 ? align == 0 : nil
      region = record.region
    }

    /// What the engine says. Earlier saved cues carry only the four anchor coordinates.
    fileprivate struct Record: Decodable {
      let x, y, anchorX, anchorY: Double
      let size, align: Double?
      let line: Int?
      let direction: Direction?
      let region: Region?
      /// Whether the lines are at the left or the right in every language.
      let physical: Bool?
      /// Whether the anchor is at the start or the end of a line, too.
      let logicalAnchor: Bool?
    }
  }
  /// Where the cue belongs in the video. Nil if it does not say.
  public let placement: Placement?

  // Triples of UTF-16 offsets and decoration flags from the Rust parser.
  let decorations: [UInt16]?
  var colors: [UInt32?]?

  struct Frame: Decodable, Equatable, Sendable {
    struct Edge: Decodable, Equatable, Sendable {
      let size: Double
      let color: UInt32
    }
    struct Syllable: Decodable, Equatable, Sendable {
      let start, end: Int
      let progress: Double
      let secondary: UInt32
      let outline: Bool
    }
    let opacity, scaleX, scaleY, rotation, size: Double
    let rgba: UInt32
    let outline, shadow: Edge?
    let karaoke: [Syllable]
  }

  let frame: Frame?
  private let animated: Bool
  private var events: Events?
  private var index = 0

  // The parsed script is immutable. A timeline may be sampled by both the view and PiP.
  private final class Events: @unchecked Sendable, Equatable {
    let pointer: OpaquePointer
    init(_ pointer: OpaquePointer) { self.pointer = pointer }
    deinit { xvp_apple_v1_events_close(pointer) }
    static func == (lhs: Events, rhs: Events) -> Bool { lhs === rhs }
  }

  fileprivate func sample(at time: Double) -> Self {
    guard let events else { return self }
    return withExtendedLifetime(events) {
      let value = xvp_apple_v1_events_sample(events.pointer, UInt(index), time)
      return (try? decodePayload(Self.self, value)) ?? self
    }
  }

  /// Parse SRT, WebVTT, ASS or media-time TTML as accessible plain text. Older files that
  /// are not in UTF-8 work as well.
  @concurrent public static func parse(_ data: Data) async throws -> [Self] {
    try await parse(data, duration: nil)
  }

  @concurrent static func parse(_ data: Data, duration: TimeInterval?) async throws -> [Self] {
    try Task.checkCancellation()
    let data = data.inUTF8
    return try data.withUnsafeBytes { raw in
      let bytes = raw.bindMemory(to: UInt8.self).baseAddress
      var cues = try decodePayload(
        [Self].self, xvp_apple_v1_captions_for_media(bytes, UInt(raw.count), duration ?? 0))
      if cues.contains(where: \.animated),
        let pointer = xvp_apple_v1_events_open(bytes, UInt(raw.count))
      {
        let events = Events(pointer)
        for i in cues.indices where cues[i].animated {
          cues[i].index = i
          cues[i].events = events
        }
      }
      return cues
    }
  }
}

extension XVPCue {
  init(start: Double, end: Double, text: String, placement: Placement?, decorations: [UInt16]?) {
    self.start = start
    self.end = end
    self.text = text
    self.placement = placement
    self.decorations = decorations
    frame = nil
    animated = false
  }

  private enum CodingKeys: String, CodingKey {
    case start, end, text, placement, decorations, colors, animated, frame
  }

  public init(from decoder: Decoder) throws {
    let fields = try decoder.container(keyedBy: CodingKeys.self)
    start = try fields.decode(Double.self, forKey: .start)
    end = try fields.decode(Double.self, forKey: .end)
    let text = try fields.decode(String.self, forKey: .text)
    let place = try fields.decodeIfPresent(Placement.Record.self, forKey: .placement)
    self.text = text
    placement = place.map { Placement($0, beginsOnTheRight: text.beginsOnTheRight) }
    decorations = try fields.decodeIfPresent([UInt16].self, forKey: .decorations)
    colors = try fields.decodeIfPresent([UInt32?].self, forKey: .colors)
    frame = try fields.decodeIfPresent(Frame.self, forKey: .frame)
    animated = try fields.decodeIfPresent(Bool.self, forKey: .animated) ?? false
  }
}

extension String {
  /// Whether the first letter that has a direction runs to the left.
  var beginsOnTheRight: Bool {
    let rule = #"^\P{Bidi_Class=L}*?[\p{Bidi_Class=R}\p{Bidi_Class=AL}]"#
    let line = prefix { !$0.isNewline }
    // Unicode UAX #9, P2. A name inside a directional isolate cannot set the
    // direction of the surrounding paragraph, even when isolates are nested.
    let isolates: ClosedRange<UInt32> = 0x2066...0x2068
    guard line.unicodeScalars.contains(where: { isolates.contains($0.value) }) else {
      return line.range(of: rule, options: .regularExpression) != nil
    }
    var depth = 0
    var outer = ""
    for scalar in line.unicodeScalars {
      switch scalar.value {
      case isolates: depth += 1
      case 0x2069: depth = Swift.max(0, depth - 1)
      default: if depth == 0 { outer.unicodeScalars.append(scalar) }
      }
    }
    return outer.range(of: rule, options: .regularExpression) != nil
  }
}

extension Data {
  /// Subtitle files are often older than UTF-8. A byte order mark or the letters themselves
  /// tell what they are in.
  fileprivate var inUTF8: Data {
    if String(validating: self, as: UTF8.self) != nil { return self }
    var text: NSString?
    var isLossy: ObjCBool = false
    let encoding = NSString.stringEncoding(
      for: self, encodingOptions: [.allowLossyKey: false], convertedString: &text,
      usedLossyConversion: &isLossy)
    guard encoding != 0, let text else { return self }
    return Data((text as String).utf8)
  }
}

/// A prefix maximum makes finding overlapping active cues independent of seek direction.
struct CaptionTimeline {
  var cues: [XVPCue] = []
  private var ends: [Double] = []
  init(_ items: [XVPCue] = []) {
    for item in items { append(item) }
  }
  mutating func append(_ cue: XVPCue) {
    if let last = cues.last, last.start > cue.start {
      self = Self((cues + [cue]).sorted { $0.start < $1.start })
      return
    }
    cues.append(cue)
    ends.append(max(ends.last ?? -.infinity, cue.end))
  }
  func active(at time: Double) -> [XVPCue] {
    var low = 0
    var high = ends.count
    while low < high {
      let mid = (low + high) / 2
      if ends[mid] <= time { low = mid + 1 } else { high = mid }
    }
    var active: [XVPCue] = []
    for cue in cues[low...] {
      if cue.start > time || active.count == 8 { break }
      if cue.end > time { active.append(cue.sample(at: time)) }
    }
    return active
  }
}

/// Only changes cross the worker boundary. A service may stay on screen
/// for many pictures without receiving another pair of caption bytes.
struct BroadcastTimeline {
  struct Update: Decodable {
    let reset: Bool
    let screens: [String: String]
  }
  private struct Change {
    let time: Double
    let value: Update
    let bytes: Int
  }
  private var changes: [Change] = []
  private var bytes = 0
  private var prior: [String: (Double, String)] = [:]
  private(set) var services: [String] = []

  mutating func append(_ value: Update, at time: Double) {
    guard time.isFinite else { return }
    if let last = changes.last, time < last.time { self = .init() }
    for (name, text) in value.screens where !text.isEmpty && !services.contains(name) {
      services.append(name)
      services.sort()
    }
    let size = value.screens.values.reduce(0) { $0 + $1.utf8.count }
    changes.append(Change(time: time, value: value, bytes: size))
    bytes += size
    // Keep a single preceding state per service when evicting history.
    while changes.count > 256 || bytes > 1024 * 1024 {
      let old = changes.removeFirst()
      bytes -= old.bytes
      if old.value.reset { prior.removeAll() }
      for (name, text) in old.value.screens { prior[name] = (old.time, text) }
    }
  }

  func active(_ name: String, at time: Double) -> [XVPCue] {
    var end = Double.infinity
    func cue(_ start: Double, _ text: String) -> [XVPCue] {
      guard !text.isEmpty, time >= start else { return [] }
      return [XVPCue(start: start, end: end, text: text, placement: nil, decorations: nil)]
    }
    for change in changes.reversed() {
      let text = change.value.screens[name]
      guard text != nil || change.value.reset else { continue }
      if change.time <= time { return cue(change.time, text ?? "") }
      end = change.time
    }
    if let (start, text) = prior[name] { return cue(start, text) }
    return []
  }
}
