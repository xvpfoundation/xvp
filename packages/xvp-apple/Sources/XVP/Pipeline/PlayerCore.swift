import CoreMedia
import Foundation
import XVPBridge

/// An output with a decoder and a queue of its own.
enum Lane: CaseIterable, Sendable {
  case picture, sound

  init(_ lane: XVPLane) { self = lane == .picture ? .picture : .sound }
  var bridged: XVPLane { self == .picture ? .picture : .sound }
}

/// What to play, in the terms of the player in Rust.
struct CoreSource: Sendable {
  enum Kind: UInt32, Sendable { case unknown, stream, file }

  var address: URL
  var backups: [URL] = []
  var kind = Kind.unknown
  var start: MediaTime?
  /// The bytes are on this device, where many small reads take no time.
  var isNearby = false
  /// What a delivery network hears. Without a session it hears nothing.
  var content = ""
  var session = ""
  var usesHeaders = false
  /// Whether a second player shows the breaks of a stream.
  var playsBreaks = false
}

/// What the application, the screen and the device allow.
struct CorePreferences: Equatable, Sendable {
  var maximumBitrate: UInt64 = 0
  var liveDistance: MediaTime?
  var language = ""
  var prefersDescription: Bool?
  /// Nil for what the display showed when somebody last asked.
  var showsHighDynamicRange: Bool?
  var surface: (width: UInt32, height: UInt32) = (0, 0)
  var overload: UInt32 = 0
  var history: UInt32 = .max

  static func == (left: Self, right: Self) -> Bool {
    left.maximumBitrate == right.maximumBitrate && left.liveDistance == right.liveDistance
      && left.language == right.language && left.prefersDescription == right.prefersDescription
      && left.showsHighDynamicRange == right.showsHighDynamicRange && left.surface == right.surface
      && left.overload == right.overload && left.history == right.history
  }
}

/// One download that Rust asks for.
struct Fetch: Sendable {
  enum Reason: UInt32, Sendable { case manifest, media, key, text, preview, service }

  let id: UInt32
  let address: String
  let range: ClosedRange<UInt64>?
  let reason: Reason
  let isHeaderOnly, isFresh, isAnonymous: Bool
  let patience: Duration?
  /// To add for the delivery network.
  var headers: [String: String] = [:]
}

/// Something that Rust wants done. Texts are copied, because the next call ends them.
enum Order: Sendable {
  case fetch(Fetch)
  case cancel(UInt32)
  case supply(Lane)
  case flush(Lane)
  case clock(rate: Double, at: MediaTime?)
  case tell(News)
}

/// Owns one player in Rust and closes it at the end of its life.
///
/// It cannot be copied, so nobody can hold on to a player that is gone. Whoever owns it
/// makes one call at a time.
struct PlayerCore: ~Copyable {
  private let pointer: OpaquePointer

  init?(_ source: CoreSource, preferences: CorePreferences) {
    let backups = source.backups.map(\.absoluteString).joined(separator: "\n")
    let opened = withBridged(source.address.absoluteString) { address in
      withBridged(backups) { backups in
        withBridged(source.content) { content in
          withBridged(source.session) { session in
            withBridged(preferences) { preferences in
              var bridged = XVPPlayerSource(
                address: address, backups: backups, start: source.start?.units ?? .min,
                date: MediaTime(seconds: Date.now.timeIntervalSince1970)?.units ?? 0,
                kind: source.kind.rawValue, nearby: source.isNearby ? 1 : 0, content: content,
                session: session, in_headers: source.usesHeaders ? 1 : 0,
                breaks: source.playsBreaks ? 1 : 0)
              return xvp_apple_v1_player_open(&bridged, preferences)
            }
          }
        }
      }
    }
    guard let opened else { return nil }
    pointer = opened
  }

  deinit { xvp_apple_v1_player_close(pointer) }

  func play(_ wanted: Bool, _ moment: XVPMoment) {
    xvp_apple_v1_player_play(pointer, moment, wanted ? 1 : 0)
  }

  func seek(to time: MediaTime, _ moment: XVPMoment) {
    xvp_apple_v1_player_seek(pointer, moment, time.units)
  }

  func setRate(_ rate: Double, _ moment: XVPMoment) {
    xvp_apple_v1_player_rate(pointer, moment, rate)
  }

  func setEqualizer(_ equalizer: XVPEqualizer?) {
    (equalizer ?? .flat).gains.withUnsafeBufferPointer {
      xvp_apple_v1_player_equalizer(pointer, $0.baseAddress, UInt($0.count))
    }
  }

  func setAudioDelay(_ delay: MediaTime, _ moment: XVPMoment) {
    xvp_apple_v1_player_delay(pointer, moment, delay.units)
  }

  /// Without a choice Rust decides, and adapts to the network.
  func select(_ choice: Int?, for lane: Lane, _ moment: XVPMoment) {
    xvp_apple_v1_player_select(pointer, moment, lane.bridged, bridged(choice))
  }

  func selectSubtitle(_ choice: Int?, delay: MediaTime, _ moment: XVPMoment) {
    xvp_apple_v1_player_subtitle(pointer, moment, bridged(choice), delay.units)
  }

  func selectSecondSubtitle(_ choice: Int?, delay: MediaTime, _ moment: XVPMoment) {
    xvp_apple_v1_player_second_subtitle(pointer, moment, bridged(choice), delay.units)
  }

  func preview(at time: MediaTime?, _ moment: XVPMoment) {
    xvp_apple_v1_player_preview(pointer, moment, time?.units ?? .min)
  }

  func prefer(_ preferences: CorePreferences, _ moment: XVPMoment) {
    withBridged(preferences) { xvp_apple_v1_player_prefer(pointer, moment, $0) }
  }

  func saveMemory(_ isScarce: Bool, _ moment: XVPMoment) {
    xvp_apple_v1_player_scarce(pointer, moment, isScarce ? 1 : 0)
  }

  /// Something happened in the player that shows the breaks of a stream.
  func second(_ number: UInt32, _ event: SecondEvent, _ moment: XVPMoment) {
    let (kind, at): (XVPSecond, MediaTime) =
      switch event {
      case .ready: (.ready, .zero)
      case .at(let time): (.at, time)
      case .ended(let length): (.ended, length)
      case .failed: (.failed, .zero)
      }
    xvp_apple_v1_player_second(pointer, moment, number, kind, at.units)
  }

  func skipBreak(_ moment: XVPMoment) { xvp_apple_v1_player_skip(pointer, moment) }

  func responded(_ id: UInt32, _ answer: Answer, _ moment: XVPMoment) {
    withBridged(answer) { response in
      if answer.station.isEmpty && answer.interval == 0 {
        xvp_apple_v1_player_responded(pointer, moment, id, response)
      } else {
        withBridged(answer.station) { station in
          xvp_apple_v1_player_radio_response(
            pointer, moment, id, response, station, answer.interval)
        }
      }
    }
  }

  func received(_ id: UInt32, _ bytes: UnsafeRawBufferPointer, _ moment: XVPMoment) {
    let bytes = bytes.bindMemory(to: UInt8.self)
    xvp_apple_v1_player_received(pointer, moment, id, bytes.baseAddress, UInt(bytes.count))
  }

  func finished(_ id: UInt32, _ moment: XVPMoment) {
    xvp_apple_v1_player_finished(pointer, moment, id)
  }

  func broke(_ id: UInt32, _ cause: XVPCause, _ moment: XVPMoment) {
    xvp_apple_v1_player_broke(pointer, moment, id, cause)
  }

  func lost(_ lane: Lane, _ moment: XVPMoment) {
    xvp_apple_v1_player_lost(pointer, moment, lane.bridged)
  }

  func refused(_ lane: Lane, _ moment: XVPMoment) {
    xvp_apple_v1_player_refused(pointer, moment, lane.bridged)
  }

  /// The first picture, or that of the last seek, is on the screen.
  func landed(_ moment: XVPMoment) { xvp_apple_v1_player_landed(pointer, moment) }

  /// The device has no network at all, or has one again.
  func setNetwork(isAway: Bool, _ moment: XVPMoment) {
    xvp_apple_v1_player_network(pointer, moment, isAway ? 1 : 0)
  }

  func tick(_ moment: XVPMoment) { xvp_apple_v1_player_tick(pointer, moment) }

  /// The next thing to do, or nil once everything is done for now.
  func nextOrder() -> Order? {
    while true {
      let order = xvp_apple_v1_player_order(pointer)
      switch order.kind {
      case .none: return nil
      case .fetch: return .fetch(Fetch(order.fetch))
      case .cancel: return .cancel(order.number)
      case .supply: return .supply(Lane(order.lane))
      case .flush: return .flush(Lane(order.lane))
      case .clock:
        return .clock(rate: order.clock.rate, at: MediaTime(bridged: order.clock.at))
      case .status:
        return .tell(.status(CoreStatus(order.status, attempt: Int(order.number))))
      case .window: return .tell(.timeline(CoreTimeline(order.window)))
      case .news:
        // Only a mistake in the bridge can make this fail. Playback goes on without it.
        guard let news = News(json: Data(order.text)) else {
          assertionFailure("Unreadable news: \(String(order.text))")
          continue
        }
        return .tell(news)
      case .cover: return .tell(.cover(Data(order.data)))
      case .preview: return .tell(.preview(preview(order)))
      }
    }
  }

  private func preview(_ order: XVPOrder) -> CorePreview? {
    if order.data.size > 0 {
      guard let cell = CorePreview.Cell(json: Data(order.text)) else { return nil }
      return .image(Data(order.data), cell)
    }
    var pictures: [CMSampleBuffer] = []
    pictures.reserveCapacity(Int(order.number))
    while let picture = owned(xvp_apple_v1_player_preview_sample(pointer)) {
      pictures.append(picture)
    }
    let orientation = try? JSONDecoder().decode(
      CorePreview.Orientation.self, from: Data(order.text))
    let run = SampleRun(samples: pictures, orientation: orientation ?? .init())
    return pictures.isEmpty ? nil : .pictures(run)
  }

  /// The next sample for a renderer, or nil if it has every one that is here, or enough.
  func nextSample(for lane: Lane, captions: WindowCaptions? = nil) -> CMSampleBuffer? {
    if lane == .picture, let captions {
      return withExtendedLifetime(captions) {
        let owner = Unmanaged.passUnretained(captions).toOpaque()
        return owned(
          xvp_apple_v1_player_caption_pair(pointer, owner) { owner, time, first, second in
            guard let owner else { return XVPCaptionPair() }
            let captions = Unmanaged<WindowCaptions>.fromOpaque(owner).takeUnretainedValue()
            return captions.draw(
              at: time, embedded: WindowLine(first), translation: WindowLine(second))
          })
      }
    }
    return owned(xvp_apple_v1_player_sample(pointer, lane.bridged))
  }

  /// Whether it is time to prepare what comes after this source.
  var isEnding: Bool { xvp_apple_v1_player_ending(pointer) != 0 }

  /// Where another source can follow on the clock of the renderers. Nil if none can now.
  var exit: MediaTime? { MediaTime(bridged: xvp_apple_v1_player_exit(pointer)) }

  /// Where this source begins on its own timeline. Nil if it is not ready to follow another.
  var entrance: MediaTime? { MediaTime(bridged: xvp_apple_v1_player_entrance(pointer)) }

  /// Begin with what the one before knows about the connection. This comes before all else.
  func expect(_ before: borrowing PlayerCore) {
    xvp_apple_v1_player_expect(pointer, before.pointer)
  }

  /// Whether another source follows at the exit. Then this one is not over there.
  func lead(_ leads: Bool) { xvp_apple_v1_player_lead(pointer, leads ? 1 : 0) }

  /// Whether a renderer has every sample of this source, so that another one can go on there.
  func isThrough(with lane: Lane) -> Bool {
    xvp_apple_v1_player_through(pointer, lane.bridged) != 0
  }

  /// Put the beginning of the timeline at a time of the clock. Until it is there, another
  /// source plays that this one follows.
  func place(at time: MediaTime, follows: Bool) {
    xvp_apple_v1_player_place(pointer, time.units, follows ? 1 : 0)
  }

  /// When Rust wants to look at the clock again, in the units of ``now()``.
  var deadline: UInt64? {
    let deadline = xvp_apple_v1_player_deadline(pointer)
    return deadline == .max ? nil : deadline
  }

  /// Go to the next picture or to the one before. Nil if there is no such picture. A
  /// picture that is ready needs no more samples.
  func step(forward: Bool, _ moment: XVPMoment) -> (time: MediaTime, isReady: Bool)? {
    var ready: UInt32 = 0
    let time = xvp_apple_v1_player_step(pointer, moment, forward ? 1 : 0, &ready)
    return MediaTime(bridged: time).map { ($0, ready != 0) }
  }

  var health: CoreHealth { CoreHealth(xvp_apple_v1_player_health(pointer)) }

  /// The stretches of the timeline that can be shown without the network.
  var buffered: [Range<Double>] {
    withUnsafeTemporaryAllocation(of: Int64.self, capacity: 64) { pairs in
      let count = xvp_apple_v1_player_buffered(pointer, pairs.baseAddress, 32)
      return (0..<min(Int(count), 32)).compactMap { index in
        let start = MediaTime(units: pairs[2 * index]).seconds
        let end = MediaTime(units: pairs[2 * index + 1]).seconds
        return start < end ? start..<end : nil
      }
    }
  }

  /// Nanoseconds on a clock that goes on while the device sleeps. A live stream does too.
  static func now() -> UInt64 { clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) }
}

/// What a server said before the first byte, or a disk that answers like one.
struct Answer: Sendable {
  var status: Int
  var length: Int64?
  var wait: Duration?
  var range = "", version = "", date = "", address = ""
  var station = ""
  var interval: UInt32 = 0
  /// Whether it comes from this device, so that its speed says nothing about the network.
  var isNearby = false
}

/// Samples in decoding order that travel to a decoder together.
///
/// A sample buffer does not change once it is made, and nobody else has these.
struct SampleRun: @unchecked Sendable {
  let samples: [CMSampleBuffer]
  let orientation: CorePreview.Orientation
}

private func bridged(_ choice: Int?) -> Int32 { choice.flatMap(Int32.init(exactly:)) ?? -1 }

private func milliseconds(_ duration: Duration) -> Int64 {
  Int64((duration / .milliseconds(1)).rounded())
}

/// Take over a reference that Rust gave away.
private func owned(_ sample: UnsafeMutableRawPointer?) -> CMSampleBuffer? {
  sample.map { Unmanaged<CMSampleBuffer>.fromOpaque($0).takeRetainedValue() }
}

/// Lend a text to Rust for the length of a call.
func withBridged<Result>(_ text: String, _ body: (XVPText) -> Result) -> Result {
  var text = text
  return text.withUTF8 { bytes in
    bytes.withMemoryRebound(to: CChar.self) {
      body(XVPText(bytes: $0.baseAddress, size: UInt($0.count)))
    }
  }
}

func withBridged<Result>(
  _ answer: Answer, _ body: (UnsafePointer<XVPResponse>) -> Result
) -> Result {
  withBridged(answer.range) { range in
    withBridged(answer.version) { version in
      withBridged(answer.date) { date in
        withBridged(answer.address) { address in
          let response = XVPResponse(
            length: answer.length ?? -1, wait_ms: answer.wait.map(milliseconds) ?? -1,
            range: range, version: version, date: date, address: address,
            status: UInt32(clamping: answer.status), nearby: answer.isNearby ? 1 : 0)
          return withUnsafePointer(to: response, body)
        }
      }
    }
  }
}

private func withBridged<Result>(
  _ preferences: CorePreferences, _ body: (UnsafePointer<XVPPlayerPreferences>) -> Result
) -> Result {
  withBridged(preferences.language) { language in
    let bridged = XVPPlayerPreferences(
      max_bitrate: preferences.maximumBitrate,
      distance: preferences.liveDistance?.units ?? .min,
      language: language,
      description: preferences.prefersDescription.map { $0 ? 1 : 0 } ?? -1,
      high_dynamic_range: preferences.showsHighDynamicRange ?? HighDynamicRange.isShown ? 1 : 0,
      width: preferences.surface.width, height: preferences.surface.height,
      overload: preferences.overload, history: preferences.history)
    return withUnsafePointer(to: bridged, body)
  }
}

extension Data {
  init(_ text: XVPText) {
    self = text.bytes.map { Data(bytes: $0, count: Int(text.size)) } ?? Data()
  }
}

extension String {
  init(_ text: XVPText) { self.init(decoding: Data(text), as: UTF8.self) }
}

extension Fetch {
  fileprivate init(_ fetch: XVPFetch) {
    id = fetch.id
    address = String(fetch.address)
    let first = UInt64(exactly: fetch.first)
    let last = UInt64(exactly: fetch.last)
    range = if let first, let last, first <= last { first...last } else { nil }
    reason = Reason(rawValue: fetch.reason.rawValue) ?? .media
    isHeaderOnly = fetch.header != 0
    isFresh = fetch.fresh != 0
    isAnonymous = fetch.anonymous != 0
    patience = fetch.patience_ms < 0 ? nil : .milliseconds(fetch.patience_ms)
    for line in String(fetch.headers).split(separator: "\n") {
      let parts = line.split(separator: ":", maxSplits: 1)
      if parts.count == 2 { headers[String(parts[0])] = String(parts[1]) }
    }
  }
}
