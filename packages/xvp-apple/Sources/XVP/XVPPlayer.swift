import AVKit
import Network
import Observation
import XVPBridge

#if os(iOS) || os(tvOS)
  import UIKit
#endif

/// One independently controlled playback session. Keep it in SwiftUI state.
/// AVFoundation owns playback timing and native output. Rust owns transport
/// intent and the budget for recovering a previously playable live stream.
@MainActor @Observable
public final class XVPPlayer {
  /// Automatic keeps AVPlayer for native formats. Software forces XVP decoding
  /// for files and raw streams. HLS always uses the native adaptive player.
  public enum Decoding: Sendable {
    /// AVPlayer for what it knows, and the reader for the rest.
    case automatic
    /// Only AVPlayer. Options that need the reader are an error.
    case native
    /// The reader. AVPlayer still plays HLS.
    case software
  }

  /// Current transport state. A buffering player can still have an active play request.
  public enum State: UInt32, Sendable {
    /// A source is opening.
    case loading
    /// Ready, and not playing.
    case paused
    /// Wants to play, and media is on its way.
    case buffering
    /// The position moves on.
    case playing
    /// The connection was lost, and the player tries again.
    case reconnecting
    /// Everything was played. ``XVPPlayer/play()`` starts over.
    case ended
    /// Playback is over. ``XVPPlayer/error`` says why.
    case failed
    /// Nothing is open.
    case idle
  }

  /// What the player is doing.
  public private(set) var state: State = .idle
  /// Why playback failed. Nil if it did not.
  public private(set) var error: XVPError?
  /// Seconds on the presentation timeline. A live window can start above zero.
  public private(set) var currentTime: TimeInterval = 0
  /// Finite media length, or nil when unknown or live.
  public private(set) var duration: TimeInterval?
  /// Whether the source is a live stream.
  public private(set) var isLive = false
  /// Playback intent survives buffering and reconnects.
  public private(set) var wantsPlayback = false
  private var reverseID: UUID?
  /// Silent descending picture playback keeps the forward transport paused.
  public var isReversing: Bool { reverseID != nil }

  private func takeLocalControl() {
    syncFollower = nil
    if scanningSilence { cancelPreview() }
    if reverseID != nil { reverseID = nil }
  }

  /// How often the player tried to connect again since the source opened.
  public private(set) var reconnectAttempts = 0
  /// Track identifiers belong to one connected reader. A retained surface
  /// during backoff has no selectable tracks until the next inventory arrives.
  public private(set) var media: XVPMedia?
  /// Current untrusted plain-text ICY title at the output clock, if any.
  public private(set) var radioTitle: String?

  /// Optional current plain-text ID3 title and its presentation interval.
  /// Only native, unmanaged items with finite timed title groups qualify.
  /// Treat the text as untrusted. Set nil to detach the output.
  @ObservationIgnored public var onNativeTitle: (@MainActor (String, Range<TimeInterval>) -> Void)?
  {
    didSet { attachTitles(to: output.currentItem) }
  }
  @ObservationIgnored private var nativeTitles: NativeTitles?

  private func attachTitles(to item: AVPlayerItem?) {
    nativeTitles?.stop()
    nativeTitles = nil
    guard let item, managedAsset == nil, onNativeTitle != nil else { return }
    nativeTitles = NativeTitles(player: self, item: item)
  }

  /// The current reader's event window, ordered by onset. Events can
  /// arrive ahead of playback. Filter by currentTime before presenting.
  public private(set) var timedEvents: [XVPTimedEvent] = []

  /// Return event onsets within a half-open interval of presentation seconds.
  public func timedEvents(in range: Range<TimeInterval>) -> [XVPTimedEvent] {
    timedEvents.filter { range.contains($0.start) }
  }

  /// The text of ``activeCues``, one after the other. Nil if there is none.
  public private(set) var caption: String?
  /// In-band services observed on the current reader, such as CC1 and SERVICE1.
  public private(set) var captionServices: [String] = []
  /// The broadcast captions that are chosen, from ``captionServices``. Nil if they are off.
  public private(set) var captionService: String?
  /// Active text and placement for hosts that provide their own caption UI.
  public private(set) var activeCues: [XVPCue] = []
  /// Cues from the independently timed translation overlay.
  public private(set) var secondaryCues: [XVPCue] = []
  @ObservationIgnored private var secondaryTrack: CaptionTimeline?
  @ObservationIgnored private var secondaryRequest = UUID()
  /// Seconds to shift ``secondaryCues``, from -60 to 60. Positive values display them later. Other
  /// values are ignored.
  public var secondarySubtitleDelay: TimeInterval = 0 {
    didSet {
      guard secondarySubtitleDelay.isFinite, abs(secondarySubtitleDelay) <= 60 else {
        secondarySubtitleDelay = oldValue
        return
      }
      updateSecondary()
    }
  }

  var accessibleCaptions: String? {
    guard !secondaryCues.isEmpty else { return caption }
    return ([caption].compactMap { $0 } + secondaryCues.map(\.text)).joined(separator: "\n")
  }

  /// Seconds to shift captions. Positive values display them later.
  public var subtitleDelay: Double = 0 {
    didSet {
      guard subtitleDelay.isFinite, abs(subtitleDelay) <= 60 else {
        subtitleDelay = oldValue
        return
      }
      updateCaption()
      guard let software else { return }
      xvp_apple_v1_delay(software.worker, subtitleDelay)
      guard state == .paused, let id = connection, seekableRange != nil,
        externalData != nil || options.subtitleTrack != nil
      else { return }
      if let target = requestedPosition {
        // Refresh queued pictures at the user's destination without replacing
        // the seek operation or its waiter. A reader still opening already
        // shares the new delay and must keep its initial inventory event.
        if software.inventory != nil { _ = software.seek(to: target) }
        return
      }
      let operation = seekID
      Task { [weak self] in
        guard let self, self.connection == id, self.seekID == operation,
          self.requestedPosition == nil, self.state == .paused
        else { return }
        try? await self.seek(to: self.currentTime)
      }
    }
  }
  @ObservationIgnored private var subtitleID = UUID()
  @ObservationIgnored private var externalData: Data?
  var drawsCaptions: Bool {
    software != nil && !(external != nil && externalData == nil)
      && !(external == nil && captionService != nil)
  }
  @ObservationIgnored private var external: CaptionTimeline?
  @ObservationIgnored private var metadataTask: Task<Void, Never>?
  // The connection whose enabled system tracks were confirmed decodable.
  @ObservationIgnored private var decodable: UUID?
  @ObservationIgnored private var decodableTask: Task<Void, Never>?
  // A detached layer may have no displayed pixels. A separate local decode
  // is safe only when it can reproduce the picture without a subtitle pass.
  var snapshotOperation: UUID { seekID }
  var snapshotFile: URL? {
    guard managedAsset == nil, !isLive, options.subtitleTrack == nil, externalData == nil,
      let url = source?.url, url.isFileURL,
      !["m3u", "pls", "mpd", "m3u8"].contains(url.pathExtension.lowercased())
    else { return nil }
    return url
  }

  /// How the picture fills its view. ``XVPVideoSizing/fit`` unless you say something else.
  public var videoSizing: XVPVideoSizing = .fit {
    didSet { software?.layer.videoGravity = videoSizing.gravity }
  }
  /// Inline reader framing. Set nil to reset. AVPlayer uses its native layout.
  public var videoTransform: XVPVideoTransform?
  /// What the reader has passed on to its outputs. AVPlayer does not count here.
  public private(set) var progress = XVPProgress()
  /// Target of an outstanding seek. Cleared when the player lands or closes.
  public private(set) var requestedPosition: Double?
  /// The half-open section repeated within the current playback generation.
  public private(set) var loopRange: Range<TimeInterval>?
  @ObservationIgnored private var pendingLoop: UUID?
  @ObservationIgnored private var loopObserver: Any?
  @ObservationIgnored private var nativeEndSeek: UUID?
  /// What the source was opened with, and what changed since.
  public private(set) var options = XVPOptions()
  private(set) var calibration: RouteCalibration?
  /// Extra measured sound latency on this route, cleared on route or item change.
  public var calibratedRouteLatency: TimeInterval { calibration?.seconds ?? 0 }
  private func correctedDelay(_ manual: TimeInterval) -> TimeInterval {
    manual - calibratedRouteLatency
  }
  @ObservationIgnored weak var nowPlaying: XVPNowPlaying?

  /// Ask AVPlayer to keep playing audio when video leaves the foreground.
  /// False restores the system policy. On iOS and tvOS the host needs a playback audio
  /// session and the audio background mode. This does not start playback.
  public var prefersNativeBackgroundAudio = false {
    didSet {
      output.audiovisualBackgroundPlaybackPolicy =
        prefersNativeBackgroundAudio ? .continuesIfPossible : .automatic
    }
  }

  /// Allow AVPlayer to switch video to an external playback route.
  /// This does not control screen mirroring or the system audio route.
  public var allowsExternalVideo = true {
    didSet { output.allowsExternalPlayback = allowsExternalVideo }
  }

  /// AVPlayer is presenting video externally. Audio alone does not set this.
  public internal(set) var isVideoPlayingExternally = false
  @ObservationIgnored private let hub = EventHub()
  @ObservationIgnored private var renderer: SoftwareOutput?
  @ObservationIgnored private var retiring: [UInt64] = []
  @ObservationIgnored var previewWorker: UInt64 = 0
  @ObservationIgnored var scanningSilence = false
  @ObservationIgnored var previewRequest = UUID()
  @ObservationIgnored var previewTrack: XVPPreviewTrack?
  var previewRevision = UUID()

  /// Observe playback transitions across source changes until the player is released.
  public func events() -> AsyncStream<XVPPlaybackEvent> { hub.subscribe() }

  /// Get a local JSON snapshot for the current source, including up to 128
  /// recent events. No source, content, identifiers or absolute times. Call
  /// before closing. Playback never sends this report to a service.
  public func playbackReport() -> String? { session?.report() }

  private func emit(_ kind: XVPPlaybackEvent.Kind) {
    switch kind {
    case .state(.paused): session?.record(.paused)
    case .state(.playing): session?.record(.playing)
    case .state(.buffering): session?.record(.buffering)
    case .state(.reconnecting): session?.record(.reconnecting)
    case .state(.ended): session?.record(.ended)
    case .state(.failed): session?.record(.error)
    case .fallback, .outputReset: session?.record(.outputChange)
    default: break
    }
    switch kind {
    case .state(.failed), .finished(.failed), .finished(.closed): nowPlaying?.stop()
    case .state, .seeked: nowPlaying?.publish()
    default: break
    }
    hub.send(kind, position: currentTime, attempts: reconnectAttempts)
  }

  #if os(macOS)
    private(set) var audioWatch: MacAudioWatch?
    @ObservationIgnored private var audioRequest = UUID()

    /// The explicit per-player destination, or nil to follow the system default.
    public var selectedAudioOutput: XVPMacAudioOutput? { audioWatch?.output }

    /// Keep the selection across items and both renderers. An unplug pauses
    /// playback and restores the default route without resuming automatically.
    @available(macOS 15, *)
    public func selectAudioOutput(_ device: XVPMacAudioOutput?) async throws {
      try Task.checkCancellation()
      let request = UUID()
      audioRequest = request
      guard let device else {
        try restoreDefaultAudioOutput()
        return
      }
      let watch = try await MacAudioWatch.start(device) { [weak self] in
        self?.audioOutputLost($0)
      }
      try Task.checkCancellation()
      guard request == audioRequest else { throw CancellationError() }
      try setAudioOutput(watch)
    }

    /// Use a device that somebody watches, or nil for the default of the system. Whoever
    /// watches it calls this again when it goes away.
    @available(macOS 15, *)
    func setAudioOutput(_ watch: MacAudioWatch?) throws {
      guard let watch, let device = watch.output else { return try restoreDefaultAudioOutput() }
      if output.audioOutputDeviceUniqueID != device.uid {
        output.audioOutputDeviceUniqueID = device.uid
      }
      renderer?.pinAudioOutput(device.uid)
      let changed = selectedAudioOutput?.uid != device.uid
      audioWatch = watch
      if changed, let calibration { invalidateCalibration(calibration) }
    }

    @available(macOS 15, *)
    func audioOutputLost(_ watch: MacAudioWatch) {
      guard audioWatch === watch else { return }
      if session != nil { pause() }
      if let calibration { invalidateCalibration(calibration) }
      // If the default cannot be monitored, leave the old selection visible
      // and the transport paused so the host can explicitly retry.
      try? restoreDefaultAudioOutput()
    }

    @available(macOS 15, *)
    private func restoreDefaultAudioOutput() throws {
      guard audioWatch != nil else { return }
      try renderer?.restoreDefaultAudioOutput()
      if output.audioOutputDeviceUniqueID != nil { output.audioOutputDeviceUniqueID = nil }
      audioWatch = nil
      if let calibration { invalidateCalibration(calibration) }
    }
  #endif

  /// Linear gain in the range 0...1. Muting preserves this value.
  public var volume: Float {
    get { output.volume }
    set {
      guard (0...1).contains(newValue) else { return }
      output.volume = newValue
      software?.volume = newValue
    }
  }
  /// Play without sound. ``volume`` keeps its value.
  public var isMuted = false {
    didSet {
      output.isMuted = isMuted
      software?.isMuted = isMuted
    }
  }

  /// True for the Rust reader, including when it uses VideoToolbox for video.
  public var usesSoftwareDecoding: Bool { software != nil }
  private(set) var software: SoftwareOutput?
  // Selecting a track restarts the reader, even when it turns embedded text off.
  var windowCaptions: WindowCaptions? {
    didSet { software?.windowCaptions = windowCaptions }
  }
  @ObservationIgnored private var displayPump: DisplayPump?
  /// For future HTTP(S) retries, wait up to five extra seconds when
  /// the system reports no path. Never skips the normal retry delay.
  /// Without it, a stream that played still outlasts an outage, and
  /// goes on as soon as the system has a path again.
  public var waitsForNetworkRecovery = false
  @ObservationIgnored private(set) var pathRetry: PathRetry?
  @ObservationIgnored private var network: Task<Void, Never>?
  /// Allow a bounded reserve of small CPU-decoded live DASH pictures
  /// at normal speed. Defaults to false. A memory warning turns it off.
  public var prefersLiveDASHReserve = false
  /// Ask Core Animation for a foreground callback rate based on the
  /// reader's measured picture cadence. The system chooses the actual rate.
  /// On tvOS this is independent of the full-screen HDMI mode hint.
  public var prefersMatchingDisplayRate = false
  /// Poll this snapshot during playback. Nil while a rate is unavailable.
  public var displayTiming: XVPDisplayTiming? { displayPump?.timing }
  #if os(macOS) || os(tvOS)
    /// Permit up to eight extra high-rate pictures (24 MiB) per continuous
    /// period of backpressure. At most twelve (36 MiB) may remain held across
    /// refills. Off by default. Memory pressure disables this option.
    public var prefersPictureReserve = false
  #endif
  @ObservationIgnored private var softwareTask: Task<Void, Never>?
  @ObservationIgnored private var initialPollDeadline = ContinuousClock.now
  @ObservationIgnored private var nextProgressCheck = ContinuousClock.now
  @ObservationIgnored private var decoding: Decoding = .automatic
  @ObservationIgnored private var useSoftware = false
  @ObservationIgnored private var nativeHLS = false
  private var canFallbackToReader: Bool { decoding == .automatic && !nativeHLS }

  @ObservationIgnored let output = {
    let output = AVPlayer()
    // On a Mac this is off unless somebody asks for it.
    output.preventsDisplaySleepDuringVideoPlayback = true
    return output
  }()
  @ObservationIgnored private var session: Session?
  @ObservationIgnored weak var syncFollower: XVPSyncFollower?
  var syncSource: Session? { opening == nil ? session : nil }
  @ObservationIgnored var gatewayRequest: GatewayRequest?
  @ObservationIgnored var gatewayOutput: XVPGatewayOutput?
  @ObservationIgnored private var bearer: BearerSession?
  /// Changes the requests of the reader. Set it before you open a source.
  @ObservationIgnored var prepareRequest: RequestPreparation?
  @ObservationIgnored private var source: PlaybackSource?
  private(set) var managedAsset: ManagedAsset?
  /// AVPlayer is obscuring output because external protection is insufficient.
  /// False does not certify a connected display or a particular HDCP version.
  public private(set) var isOutputObscured = false
  @ObservationIgnored private var alternatives: [URL] = []
  /// Zero on the primary. A pending retry retains the current index.
  public private(set) var endpointIndex = 0
  @ObservationIgnored private var opening: CheckedContinuation<Void, Error>?
  @ObservationIgnored private var playOnOpen = false
  @ObservationIgnored private var seekID = UUID()
  private(set) var connection: UUID?
  @ObservationIgnored private var observations: [NSKeyValueObservation] = []
  @ObservationIgnored private var notifications: [NSObjectProtocol] = []
  @ObservationIgnored private var timeObserver: Any?
  @ObservationIgnored private var deadline: Task<Void, Never>?
  @ObservationIgnored private var retry: Task<Void, Never>?
  @ObservationIgnored private var watchdog: Task<Void, Never>?

  @ObservationIgnored private var picture: SamplePictureInPicture?
  @ObservationIgnored private var audioNotifications: AudioNotifications?
  @ObservationIgnored private var interrupted = false
  /// Whether it played to its end, and nobody has paused since. Whoever goes back from there
  /// goes on watching.
  @ObservationIgnored private var hasWatched = false

  #if os(iOS) || os(tvOS)
    @ObservationIgnored private var memoryWarning: NSObjectProtocol?
  #elseif os(macOS)
    @ObservationIgnored private var pressure: DispatchSourceMemoryPressure?

    func relieveMemoryPressure() {
      prefersPictureReserve = false
      prefersLiveDASHReserve = false
      software?.discardRemotePreview()
      cancelPreview()
      ThumbnailContext.shared.clearCaches()
    }
  #endif

  public init(handleAudioInterruptions: Bool = false) {
    #if os(iOS) || os(tvOS)
      memoryWarning = NotificationCenter.default.addObserver(
        forName: UIApplication.didReceiveMemoryWarningNotification, object: nil, queue: .main
      ) { [weak self] _ in
        MainActor.assumeIsolated {
          // Leave the active playback queue and host-owned tracks intact.
          // Cancel the independent preview decoder, including any pending scan.
          guard let self else { return }
          self.prefersLiveDASHReserve = false
          #if os(tvOS)
            self.prefersPictureReserve = false
            self.software?.discardRemotePreview()
          #endif
          self.cancelPreview()
          ThumbnailContext.shared.clearCaches()
        }
      }
    #elseif os(macOS)
      let source = DispatchSource.makeMemoryPressureSource(
        eventMask: [.warning, .critical], queue: .main)
      source.setEventHandler { [weak self] in
        MainActor.assumeIsolated { self?.relieveMemoryPressure() }
      }
      source.activate()
      pressure = source
    #endif
    if handleAudioInterruptions { audioNotifications = AudioNotifications(player: self) }
  }

  func interruption(began: Bool, resume: Bool) {
    if began {
      takeLocalControl()
      if wantsPlayback || playOnOpen {
        interrupted = true
        send(.pause)
      }
    } else {
      let shouldPlay = interrupted && resume
      interrupted = false
      if shouldPlay { play() }
    }
  }

  /// Use this controller for custom sample-buffer controls. Native playback uses AVKit.
  public var pictureInPictureController: AVPictureInPictureController? { samplePicture?.controller }

  var samplePicture: SamplePictureInPicture? {
    guard let software else { return nil }
    if picture == nil { picture = SamplePictureInPicture(player: self, layer: software.layer) }
    return picture
  }

  private var nativeBuffer: [Range<Double>] = []
  private var nativeWindow: ClosedRange<Double>?

  /// Locally available presentation intervals in seconds. AVPlayer reports
  /// loaded ranges. Sample playback reports renderer submissions shared by
  /// the selected tracks from the published playhead. Gaps remain separate.
  public var bufferedRanges: [Range<Double>] {
    guard state != .idle, state != .failed, state != .reconnecting else { return [] }
    guard let software else { return nativeBuffer }
    // Sample submissions can outpace the display. While playing, refresh
    // observers on the playhead cadence. Paused preroll has no clock ticks.
    if state != .playing { _ = progress }
    // Reading the renderer clock again would introduce a phantom gap between
    // currentTime and the first span on every tick, including for VoiceOver.
    return software.bufferedRanges(from: currentTime)
  }

  /// Finite duration or the latest live window reported by DASH or AVPlayer.
  public var seekableRange: ClosedRange<Double>? {
    guard options.mode != .progressive else { return nil }
    // A disconnected finite session can retain a resume target. A live
    // window belongs to its reader and cannot outlive that connection.
    guard connection != nil else {
      guard !isLive, let duration, state == .paused || state == .reconnecting else { return nil }
      return 0...duration
    }
    if let duration { return 0...duration }
    if isLive, let dash = media?.dash { return dash.seekableRange }
    return isLive ? nativeWindow : nil
  }

  isolated deinit {
    #if os(iOS) || os(tvOS)
      if let memoryWarning { NotificationCenter.default.removeObserver(memoryWarning) }
    #elseif os(macOS)
      pressure?.cancel()
    #endif
    close()
  }

  @ObservationIgnored private weak var secondaryPictures: XVPPictureOutput?

  /// Observe future reader submissions. Retain the output while needed.
  /// Calling this again replaces the previous output. The filter runs off
  /// the main actor and must treat the image and its backing buffer as
  /// read-only. Native AVPlayer items do not publish pictures here.
  /// Output uses 8-bit sRGB unless given an output-capable RGB space.
  public func makePictureOutput(
    maximumSize: Int = 960, colorSpace: CGColorSpace? = nil,
    filter: @escaping XVPPictureOutput.Filter = { $0 }
  ) -> XVPPictureOutput? {
    guard (1...4096).contains(maximumSize),
      let destination = colorSpace ?? CGColorSpace(name: CGColorSpace.sRGB),
      destination.model == .rgb, destination.supportsOutput
    else { return nil }
    return install(
      XVPPictureOutput(maximumSize: maximumSize, colorSpace: destination, filter: filter))
  }

  func install(_ output: XVPPictureOutput) -> XVPPictureOutput {
    secondaryPictures?.reset()
    secondaryPictures = output
    software?.pictureOutput = output
    return output
  }

  @ObservationIgnored private var copyingReplay = false

  /// Take a seekable copy of complete groups from this live connection.
  /// Returns nil for incomplete or unsupported input, a concurrent request,
  /// cancellation or replacement. Retained snapshots outlive the connection.
  public func replaySnapshot() async -> XVPByteSource? {
    guard !copyingReplay, !Task.isCancelled, isLive, let id = connection,
      let worker = software?.worker, worker != 0,
      (262144...8_388_608).contains(options.replayBytes)
    else { return nil }
    copyingReplay = true
    defer { copyingReplay = false }
    let source = await XVPByteSource.replay(worker, limit: options.replayBytes)
    guard !Task.isCancelled, id == connection, software?.worker == worker else { return nil }
    return source
  }

  // MARK: - Opening and playback

  // Foundation accepts out-of-range ports. An empty or overflowing port can
  // even report nil, so distinguish it from an omitted port before replacing media.
  private static func validPort(_ url: URL) -> Bool {
    guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: true),
      let host = parts.rangeOfHost, let address = parts.string
    else { return false }
    return address[host.upperBound...].first != ":" || (1...65535).contains(parts.port ?? 0)
  }

  /// Wait until the selected output can start. A replacement or cancellation stops
  /// the pending request and throws CancellationError to its caller.
  public func open(
    _ url: URL, autoplay: Bool = false, decoding: Decoding = .automatic,
    options: XVPOptions = .init()
  ) async throws {
    try await begin(.url(url), autoplay: autoplay, decoding: decoding, options: options)
  }

  /// Connect to equivalent direct public broadcasts. Only a transient
  /// HTTP response or measured live stall can advance to an alternative.
  /// The original and up to two alternatives share one retry budget.
  public func openLive(
    _ url: URL, alternatives: [URL], autoplay: Bool = false, options: XVPOptions = .init()
  ) async throws {
    let list = [url] + alternatives
    guard (1...2).contains(alternatives.count), Set(list).count == list.count,
      options.mode == .automatic || options.mode == .live,
      options.headers.isEmpty, options.adaptiveMirrorOrigin == nil,
      options.videoTrack == nil, options.subtitleTrack == nil, options.audioTrack == nil,
      list.allSatisfy({ address in
        let scheme = address.scheme?.lowercased()
        return (scheme == "https" || (scheme == "http" && address.host == "127.0.0.1"))
          && scheme == url.scheme?.lowercased() && address.host?.isEmpty == false
          && Self.validPort(address) && address.user == nil && address.password == nil
          && address.query == nil
          && address.fragment == nil && address.baseURL == nil
          && !["m3u8", "mpd", "m3u", "pls"].contains(address.pathExtension.lowercased())
      })
    else { throw XVPError.invalidSource }
    var live = options
    live.mode = .live
    live.alternateSources = true
    try await begin(
      .url(url), autoplay: autoplay, decoding: .software, options: live,
      alternatives: alternatives)
  }

  /// Use the Rust reader and allow one host-supplied bearer replacement.
  /// Supply only the token, without the Bearer prefix. A direct 401 at the
  /// original origin can invoke the provider unless Retry-After is present.
  /// Use HTTPS. Numeric loopback HTTP is supported for local fixtures.
  public func open(
    _ url: URL, autoplay: Bool = false, options: XVPOptions = .init(),
    renewingBearer provider: @escaping @Sendable () async throws -> String
  ) async throws {
    guard
      url.scheme?.lowercased() == "https"
        || (url.scheme?.lowercased() == "http" && url.host == "127.0.0.1"),
      url.pathExtension.lowercased() != "m3u8"
    else { throw XVPError.invalidSource }
    try await begin(.url(url), autoplay: autoplay, decoding: .software, options: options) {
      self.bearer = BearerSession(provider)
    }
  }

  /// Play bytes of the application with the reader.
  ///
  /// - Throws: ``XVPError/invalidSource`` if the source is empty, if ``XVPOptions/headers`` has
  ///   any, or if the mode is live or progressive. Otherwise what stops it from opening.
  public func open(_ source: XVPByteSource, autoplay: Bool = false, options: XVPOptions = .init())
    async throws
  {
    try await begin(.bytes(source), autoplay: autoplay, decoding: .software, options: options)
  }

  func begin(
    _ input: PlaybackSource, autoplay: Bool, decoding: Decoding, options: XVPOptions,
    alternatives: [URL] = [], onReplacement: () -> Void = {}
  ) async throws {
    try Task.checkCancellation()
    switch input {
    case .url(let url):
      guard
        url.isFileURL
          || (["https", "http"].contains(url.scheme?.lowercased() ?? "")
            && url.host?.isEmpty == false && url.user == nil && url.password == nil
            && Self.validPort(url))
      else { throw XVPError.invalidSource }
      guard
        !options.requiresReader || (decoding != .native && url.pathExtension.lowercased() != "m3u8")
      else { throw XVPError.invalidSource }
    case .bytes(let source):
      guard source.length > 0, source.length <= 1 << 53, options.headers.isEmpty,
        options.mode == .automatic || options.mode == .finite
      else { throw XVPError.invalidSource }
    }
    guard !options.broadcastCaptions || options.subtitleTrack == nil,
      (-12.0...12.0).contains(options.pitchSemitones),
      !options.surround || (options.audioMix == nil && options.pitchSemitones == 0),
      options.pitchSemitones == 0 || (options.mode != .live && options.mode != .progressive)
    else { throw XVPError.invalidSource }
    guard abs(options.audioDelay) <= options.audioDelayLimit(for: input.url) else {
      throw XVPError.audioDelayUnavailable
    }
    close()
    // The queue follows the active source, including while its output is loading.
    onReplacement()
    hub.begin()
    self.options = options
    let id = UUID()
    source = input
    self.decoding = decoding
    nativeHLS = input.url?.pathExtension.lowercased() == "m3u8"
    useSoftware =
      options.requiresReader || decoding == .software
      || (decoding == .automatic
        && input.url?.absoluteString.withCString { xvp_apple_v1_prefers_software($0) != 0 } == true)
    self.alternatives = alternatives
    let transport = Session(backups: UInt8(clamping: alternatives.count))
    session = transport
    let transportID = transport.id
    playOnOpen = autoplay
    wantsPlayback = autoplay
    state = .loading
    emit(.state(state))
    if let url = input.url, !url.isFileURL {
      network = Task { [weak self] in
        for await path in NWPathMonitor() {
          guard !Task.isCancelled else { return }
          self?.setNetwork(isAway: path.status == .unsatisfied)
        }
      }
    }
    try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        opening = continuation
        connect(id)
      }
      try Task.checkCancellation()
      guard session === transport, connection == id || (!alternatives.isEmpty && connection != nil)
      else { throw CancellationError() }
      if playOnOpen { play() }
    } onCancel: {
      Task { @MainActor [weak self] in
        // The first endpoint may already have retired during backoff.
        if self?.connection == id || (!alternatives.isEmpty && self?.session?.id == transportID) {
          self?.close()
        }
      }
    }
  }

  /// Resume or replay a completed item.
  public func play() {
    takeLocalControl()
    interrupted = false
    if state == .ended {
      hub.begin()
      if software != nil { restartSoftware(at: 0) } else { output.seek(to: .zero) }
    }
    send(.play)
  }

  /// Stop at this position until somebody calls ``play()``.
  public func pause() {
    stopCatchUp()
    takeLocalControl()
    interrupted = false
    hasWatched = false
    send(.pause)
  }

  /// Update subsequent PCM blocks without reopening or interrupting playback.
  /// Returns false when no active Rust reader can accept the change.
  @discardableResult public func setEqualizer(_ equalizer: XVPEqualizer?) -> Bool {
    guard let software, software.ready else { return false }
    let accepted = (equalizer ?? .flat).gains.withUnsafeBufferPointer {
      xvp_apple_v1_equalizer(software.worker, $0.baseAddress, UInt($0.count)) != 0
    }
    if accepted { options.equalizer = equalizer }
    return accepted
  }

  /// Adjust the current reader's audio within its configured range. Finite items
  /// refill at the current position. Broadcasts keep their connection.
  public func setAudioDelay(_ seconds: TimeInterval) async throws {
    try Task.checkCancellation()
    let limit = options.audioDelayLimit(for: source?.url)
    guard abs(seconds) <= limit, abs(correctedDelay(seconds)) <= limit,
      let software, requestedPosition == nil,
      software.setAudioDelay(correctedDelay(seconds))
    else { throw XVPError.audioDelayUnavailable }
    guard seconds != options.audioDelay else { return }
    options.audioDelay = seconds
    if !isLive, seekableRange != nil {
      try await seek(to: software.position)
    }
  }

  /// Advance PCM by the measured residual sound latency after system synchronization.
  /// Use zero to clear. Finite, seekable reader output only. The manual delay
  /// minus this correction must stay within the configured range.
  public func setRouteLatency(_ seconds: TimeInterval) async throws {
    try Task.checkCancellation()
    guard (0...0.2).contains(seconds), !isLive, seekableRange != nil,
      let software, requestedPosition == nil,
      media?.tracks.contains(where: {
        $0.kind == .audio && $0.selected
      }) == true
    else { throw XVPError.audioDelayUnavailable }
    guard seconds != calibratedRouteLatency else { return }
    #if os(macOS)
      let next = seconds == 0 ? nil : try RouteCalibration(seconds, player: self)
    #else
      let next =
        seconds == 0
        ? nil : RouteCalibration(seconds, player: self, observeReset: audioNotifications == nil)
    #endif
    guard abs(options.audioDelay - seconds) <= options.audioDelayLimit(for: source?.url),
      software.setAudioDelay(options.audioDelay - seconds)
    else {
      throw XVPError.audioDelayUnavailable
    }
    calibration = next
    try await seek(to: software.position)
  }

  func invalidateCalibration(_ previous: RouteCalibration) {
    guard calibration === previous else { return }
    calibration = nil
    guard let software, let connection, state != .ended else { return }
    let target = requestedPosition ?? software.position
    // Refill in place so the same caller can finish its pending seek.
    if software.setAudioDelay(options.audioDelay, duringSeek: requestedPosition != nil) {
      seekSoftware(to: target, connection: connection)
    } else {
      restartSoftware(at: target)
    }
  }

  // MARK: - Navigation and section repeats

  /// Whether this output can attempt a forward step. The last picture
  /// is detected by stepping and returns nil.
  public var canStepForward: Bool {
    guard connection != nil, !isLive, seekableRange != nil, requestedPosition == nil,
      state == .paused || state == .playing || state == .buffering
    else { return false }
    if let software {
      return software.ready && media?.tracks.contains(where: { $0.kind == .video }) == true
    }
    return managedAsset == nil && output.currentItem?.canStepForward == true
  }

  /// Whether this output can attempt a backward step. A reader with no
  /// measured predecessor after a random seek can still reject the attempt.
  public var canStepBackward: Bool {
    guard connection != nil, !isLive, seekableRange != nil, requestedPosition == nil,
      state == .paused || state == .playing || state == .buffering
    else { return false }
    if let software {
      return software.ready && media?.dash == nil
        && media?.tracks.contains { $0.kind == .video && $0.selected } == true
    }
    return managedAsset == nil && output.currentItem?.canStepBackward == true
  }

  /// Pause and seek to the previous distinct picture. Returns nil at the
  /// beginning. Unavailable timestamps throw instead of guessing a frame rate.
  @discardableResult public func stepBackward() async throws -> TimeInterval? {
    try Task.checkCancellation()
    guard canStepBackward, let id = connection else { throw XVPError.seekUnavailable }
    pause()
    seekID = UUID()
    let operation = seekID
    guard let destination = try await previousTarget(id, operation) else { return nil }
    try await seek(to: destination)
    updateCaption()
    return currentTime
  }

  /// Step through every preceding picture of a local file until the beginning.
  /// The speed is an upper bound. Slow seeks extend the schedule. Cancelling
  /// the task or taking local control prevents the next seek.
  public func playReverse(speed: Double = 1) async throws {
    try Task.checkCancellation()
    guard (0.5...2).contains(speed), canStepBackward, let id = connection,
      source?.url?.isFileURL == true, loopRange == nil, !isReversing
    else { throw XVPError.seekUnavailable }
    pause()
    let token = UUID()
    reverseID = token
    defer { if reverseID == token { reverseID = nil } }
    let start = ContinuousClock.now
    func elapsed() -> Double {
      let duration = start.duration(to: .now).components
      return Double(duration.seconds) + Double(duration.attoseconds) / 1e18
    }
    func check(_ operation: UUID? = nil) throws {
      try Task.checkCancellation()
      guard reverseID == token, connection == id, !wantsPlayback,
        operation == nil || seekID == operation
      else { throw CancellationError() }
    }
    seekID = UUID()
    var anchor = 0.0
    while true {
      let operation = seekID
      try check(operation)
      let last = software?.position ?? output.currentTime().seconds
      let previous = try await previousTarget(id, operation)
      try check(operation)
      guard let previous else { return }
      let deadline = xvp_apple_v1_reverse_deadline(last, anchor, previous, speed)
      guard deadline >= 0 else { throw XVPError.seekUnavailable }
      while true {
        let delay = deadline - elapsed()
        guard delay > 0 else { break }
        try await Task.sleep(for: .seconds(min(delay, 0.05)))
        try check(operation)
      }
      try await navigate(.time, previous, owner: .reverse)
      try check()
      if let software {
        // Audio can become ready before the requested picture. Keep the
        // seek generation until that picture reaches the video renderer.
        let operation = seekID
        try await waitForPicture(software, id, operation)
        try check(operation)
        guard let time = software.progress.firstVideoTime, abs(time - previous) < 0.001 else {
          throw XVPError.seekUnavailable
        }
      }
      guard currentTime < last, abs(currentTime - previous) < 0.001 else {
        throw XVPError.seekUnavailable
      }
      updateCaption()
      anchor = max(deadline, elapsed() - 1.0 / 60)
    }
  }

  func waitForPicture(
    _ software: SoftwareOutput, _ id: UUID, _ operation: UUID, requirePause: Bool = true
  ) async throws {
    let deadline = ContinuousClock.now + .seconds(2)
    while software.videoFrames == 0 && !software.drained {
      try Task.checkCancellation()
      guard connection == id, seekID == operation, !requirePause || !wantsPlayback else {
        throw CancellationError()
      }
      guard ContinuousClock.now < deadline else { throw XVPError.timedOut }
      try await Task.sleep(for: .milliseconds(5))
    }
    try Task.checkCancellation()
    guard connection == id, seekID == operation, self.software === software,
      !requirePause || !wantsPlayback
    else { throw CancellationError() }
  }

  private func previousTarget(_ id: UUID, _ operation: UUID) async throws -> TimeInterval? {
    if let software {
      try await waitForPicture(software, id, operation)
      let previous = xvp_apple_v1_previous_frame(
        software.worker, software.position, UInt64(software.videoFrames))
      if previous == -1 { return nil }
      if previous >= 0 { return Double(previous) / 1_000_000 }
      // A seek starting on a keyframe may have no decoded predecessor.
      // Consult the local track's presentation index without moving playback.
      guard let url = source?.url, url.isFileURL, url.host?.isEmpty != false,
        media?.tracks.filter({ $0.kind == .video }).count == 1,
        ["mp4", "mov", "m4v"].contains(url.pathExtension.lowercased())
      else { throw XVPError.seekUnavailable }
      let at = SoftwareOutput.clockTime(software.position)
      let indexed = try await Self.previousPicture(in: AVURLAsset(url: url), at: at)
      guard connection == id, seekID == operation, self.software === software, !wantsPlayback
      else { throw CancellationError() }
      guard let indexed else { return nil }
      return ceil(indexed.seconds * 1_000_000) / 1_000_000
    } else {
      guard let item = output.currentItem else { throw XVPError.seekUnavailable }
      let previous = try await Self.previousPicture(in: item.asset, at: output.currentTime())
      guard connection == id, seekID == operation, !wantsPlayback else { throw CancellationError() }
      guard let previous else { return nil }
      return previous.seconds
    }
  }

  /// Pause and advance by one actual presentation timestamp. Returns nil
  /// when there are no more video samples. Live playback cannot step.
  @discardableResult public func stepForward() async throws -> TimeInterval? {
    try Task.checkCancellation()
    guard canStepForward, let id = connection else { throw XVPError.seekUnavailable }
    pause()
    if let software, software.reverseOnly {
      try await seek(to: software.position)
      guard connection == id, !wantsPlayback else { throw CancellationError() }
    }
    seekID = UUID()
    let operation = seekID
    if let software {
      let deadline = ContinuousClock.now + .seconds(2)
      while true {
        try Task.checkCancellation()
        guard connection == id, seekID == operation, !wantsPlayback else {
          throw CancellationError()
        }
        if let next = software.advancePicture() {
          currentTime = next
          break
        }
        if software.drained { return nil }
        guard pump(id, stepping: true) != nil else {
          if let error { throw error }
          return nil
        }
        guard ContinuousClock.now < deadline else { throw XVPError.timedOut }
        try await Task.sleep(for: .milliseconds(5))
      }
    } else {
      guard let item = output.currentItem else { throw XVPError.seekUnavailable }
      let next = try await Self.nextPicture(in: item.asset, after: output.currentTime())
      guard connection == id, seekID == operation, !wantsPlayback else { throw CancellationError() }
      guard let next else { return nil }
      try await seek(to: next.seconds)
    }
    if let loopRange, !loopRange.contains(currentTime) { clearLoop() }
    updateCaption()
    return currentTime
  }

  /// Seek within a finite item or live DVR window. A superseding seek cancels the previous one.
  /// While disconnected from a finite item, this returns once the resume point
  /// is saved. Playback stays paused or in backoff until a connection opens.
  public func seek(to seconds: TimeInterval) async throws {
    try await navigate(.time, seconds)
  }

  /// Jump by a signed number of seconds. Successive jumps accumulate while a seek is pending.
  public func skip(_ seconds: TimeInterval) async throws {
    try await navigate(.offset, seconds)
  }

  /// Seek within the current file or DVR window. The endpoints are 0 and 1.
  public func seek(toFraction fraction: Double) async throws {
    try await navigate(.fraction, fraction)
  }

  /// Seek to the start of a zero-based chapter in the current inventory.
  public func seek(toChapter index: Int) async throws {
    guard let chapters = media?.chapters, chapters.indices.contains(index) else {
      throw XVPError.seekUnavailable
    }
    try await seek(to: chapters[index].start)
  }

  /// Return to the start of a finite section and repeat it until cleared.
  /// Preserve the user's play or pause intent. Live windows can expire.
  public func repeatSection(_ range: Range<TimeInterval>) async throws {
    try Task.checkCancellation()
    guard connection != nil, !isLive, let duration, seekableRange != nil, range.lowerBound >= 0,
      range.upperBound <= duration, range.upperBound - range.lowerBound >= 0.1
    else { throw XVPError.seekUnavailable }
    clearLoop()
    let request = UUID()
    pendingLoop = request
    defer { if pendingLoop == request { pendingLoop = nil } }
    try await seek(to: range.lowerBound)
    guard pendingLoop == request else { throw CancellationError() }
    guard currentTime < range.upperBound else { throw XVPError.seekUnavailable }
    takeLocalControl()
    loopRange = range
    // At EOF the boundary callback can beat AVPlayer's automatic pause.
    // A seek from that callback can land before the pause takes effect.
    // Only the item-end notification should initiate an EOF return.
    if software == nil, let id = connection, range.upperBound < duration - 0.001 {
      let boundary = CMTime(seconds: range.upperBound, preferredTimescale: 60_000)
      loopObserver = output.addBoundaryTimeObserver(
        forTimes: [NSValue(time: boundary)], queue: .main
      ) { [weak self] in
        Task { @MainActor in await self?.wrapNativeSection(id) }
      }
    }
  }

  /// Continue from the current position through the rest of the item.
  public func clearLoop() {
    pendingLoop = nil
    guard loopRange != nil else { return }
    loopRange = nil
    removeLoopObserver()
  }

  private func removeLoopObserver() {
    guard let loopObserver else { return }
    output.removeTimeObserver(loopObserver)
    self.loopObserver = nil
  }

  private enum NavigationOwner { case local, follower, reverse }
  private func navigate(
    _ kind: XVPSeekKind, _ value: Double, returningFromEnd: Bool = false,
    owner: NavigationOwner = .local
  )
    async throws
  {
    try Task.checkCancellation()
    guard let range = seekableRange, let session else {
      throw XVPError.seekUnavailable
    }
    let duration = range.upperBound
    let origin =
      requestedPosition
      ?? (connection == nil ? session.resume : software?.position ?? output.currentTime().seconds)
    let seconds = xvp_apple_v1_target(kind, value, origin, range.lowerBound, duration)
    guard seconds.isFinite else { throw XVPError.seekUnavailable }
    stopCatchUp()
    if owner == .local { takeLocalControl() }
    if let loopRange, !loopRange.contains(seconds) { clearLoop() }
    seekID = UUID()
    let operation = seekID
    let goesOn = state == .ended && hasWatched && seconds < duration
    if state == .ended { hub.begin() }
    session.record(.seek)
    guard let id = connection else {
      requestedPosition = seconds
      send(.repositioned)
      if goesOn { send(.play) }
      return
    }
    if software != nil {
      let position = max(range.lowerBound, min(duration - 0.001, seconds))
      #if os(macOS)
        let hint = !wantsPlayback && owner == .local ? MacSeekSignal.generation() : nil
      #else
        let hint: UInt64? = nil
      #endif
      seekSoftware(
        to: position, connection: id, reverse: owner == .reverse && position > 0, hint: hint)
      if goesOn { send(.play) }
      try await awaitRestart(hint: hint)
      return
    }
    let target = CMTime(seconds: seconds, preferredTimescale: 1_000_000_000)
    // Keep the consumed end across later user seeks on this item. A queued
    // end notification can arrive after more than one seek has landed.
    if returningFromEnd { nativeEndSeek = operation }
    requestedPosition = seconds
    let finished = await output.seek(to: target, toleranceBefore: .zero, toleranceAfter: .zero)
    guard id == connection, operation == seekID else { throw CancellationError() }
    requestedPosition = nil
    guard finished else { throw CancellationError() }
    try Task.checkCancellation()
    updatePosition()
    // A native seek can complete without a transport state change.
    if state == .playing, output.timeControlStatus == .playing { session.record(.playing) }
    emit(.seeked(requested: seconds, landed: currentTime))
    if currentTime < duration { send(.repositioned) }
    // AVPlayer can stop at the end while this is on its way, and nobody has paused then.
    if goesOn && hasWatched {
      send(.play)
    } else if wantsPlayback && output.rate == 0 {
      output.play()
    }
  }

  /// Rejoin the delayed live point from a fresh DASH manifest or seek to the
  /// native live edge. A paused player stays paused.
  public func goLive() async throws {
    try Task.checkCancellation()
    guard isLive, let range = seekableRange else { throw XVPError.seekUnavailable }
    if software != nil {
      seekID = UUID()
      restartSoftware(at: 0)
      try await awaitRestart()
    } else {
      try await seek(to: range.upperBound)
    }
  }

  /// Seek within the current DVR window, measuring from its last seekable
  /// point. Reject an unavailable delay instead of silently clamping it.
  public func goLive(behind seconds: TimeInterval) async throws {
    try Task.checkCancellation()
    guard isLive, let range = seekableRange, seconds.isFinite, seconds >= 0,
      seconds <= range.upperBound - range.lowerBound
    else { throw XVPError.seekUnavailable }
    try await seek(to: range.upperBound - seconds)
  }

  /// Requested distance from the seekable edge, independent of camera time.
  public private(set) var liveTarget: TimeInterval?
  @ObservationIgnored private var correctingLiveRate = false

  /// Gently catch up on native live playback at normal speed. The player
  /// never seeks to enforce this target. Pause, navigation, a speed change
  /// or disconnect cancels it. Pass nil to stop explicitly.
  @discardableResult public func setLiveTarget(_ seconds: TimeInterval?) -> Bool {
    guard let seconds else {
      stopCatchUp()
      return true
    }
    guard isLive, software == nil, let range = nativeWindow,
      seconds.isFinite, seconds >= 0.001, seconds <= range.upperBound - range.lowerBound,
      preferredRate == 1, syncFollower == nil, requestedPosition == nil,
      output.rate == 0 || output.rate == 1 || (correctingLiveRate && output.rate == 1.05)
    else { return false }
    if liveTarget != seconds {
      stopCatchUp()
      liveTarget = seconds
    }
    return true
  }

  private func stopCatchUp() {
    guard liveTarget != nil else { return }
    liveTarget = nil
    _ = session?.liveRate(target: 0, behind: 0, buffered: 0)
    if correctingLiveRate && output.rate == 1.05 { output.rate = 1 }
    correctingLiveRate = false
  }

  private func followLiveEdge() {
    guard let liveTarget, let session else { return }
    // A paused seek can still deliver a periodic observer callback after
    // the host has set a target for its next play request.
    if !wantsPlayback && output.rate == 0 { return }
    guard isLive, wantsPlayback, let window = nativeWindow, preferredRate == 1,
      output.rate == (correctingLiveRate ? 1.05 : 1)
    else {
      stopCatchUp()
      return
    }
    let end = nativeBuffer.first { $0.contains(currentTime) }?.upperBound ?? currentTime
    let ready = output.timeControlStatus == .playing && window.contains(currentTime)
    let rate = session.liveRate(
      target: liveTarget, behind: window.upperBound - currentTime,
      buffered: ready ? end - currentTime : 0)
    correctingLiveRate = rate > 1
    if output.rate != rate { output.rate = rate }
  }

  // MARK: - Playback speed

  /// Speed used when playback starts or resumes.
  public var preferredRate: Float { output.defaultRate }

  /// Instantaneous renderer clock rate. Returns zero while paused or waiting.
  public var playbackRate: Float {
    if let software { return software.clockRate }
    return output.timeControlStatus == .playing ? output.rate : 0
  }

  /// Set a persistent playback speed. Invalid speeds leave playback unchanged.
  @discardableResult public func setRate(_ rate: Float) -> Bool {
    guard (0.25...3).contains(rate) else { return false }
    setAnyRate(rate)
    return true
  }

  /// ``Player`` allows more, which the outputs can do as well.
  func setAnyRate(_ rate: Float) {
    stopCatchUp()
    takeLocalControl()
    applyRate(rate)
  }

  private func applyRate(_ rate: Float) {
    output.defaultRate = rate
    if wantsPlayback { software?.setRate(rate) }
    if output.rate != 0 { output.rate = rate }
    nowPlaying?.publish()
  }

  func correct(_ change: XVPSyncDecision, rate: Float, follower: XVPSyncFollower) async throws {
    let playing = change.playing != 0
    if !playing && wantsPlayback { send(.pause) }
    if change.target >= 0 {
      try await navigate(.time, change.target, owner: .follower)
    }
    try Task.checkCancellation()
    guard syncFollower === follower else { throw CancellationError() }
    if output.defaultRate != rate { applyRate(rate) }
    if playing && !wantsPlayback { send(.play) }
  }

  // MARK: - Captions and track selection

  /// Switch observed services without reopening or changing playback intent.
  /// A nil selection hides broadcasts. External subtitles take precedence.
  public func selectCaptionService(_ service: String?) throws {
    if let service {
      guard options.broadcastCaptions, software != nil, captionServices.contains(service) else {
        throw XVPError.invalidSource
      }
    }
    captionService = service
    updateCaption()
  }

  /// Replace the current external subtitles. Pass nil to return to the embedded track.
  public func setSubtitles(_ data: Data?) async throws {
    try await setSubtitles(data, overlay: false)
  }

  /// Request a SwiftUI overlay even for finite reader playback. This
  /// preserves the original video pixels and omits the text from PiP.
  public func setSubtitles(_ data: Data?, overlay: Bool) async throws {
    guard !overlay || data == nil || options.subtitleTrack == nil else {
      throw XVPError.invalidSource
    }
    let replacingDocument = externalData != nil
    try Task.checkCancellation()
    let request = UUID()
    subtitleID = request
    if let data {
      let id = connection
      // Replacing or disabling an overlay can keep the same native item.
      // Discard both cues and parse errors from a superseded request.
      let result: Result<[XVPCue], Error>
      do { result = .success(try await XVPCue.parse(data, duration: duration)) } catch {
        result = .failure(error)
      }
      try Task.checkCancellation()
      guard id != nil, id == connection, request == subtitleID else { throw CancellationError() }
      external = CaptionTimeline(try result.get())
    } else {
      external = nil
      externalData = nil
    }
    if software != nil, options.mode != .progressive, !isLive, !overlay || replacingDocument {
      externalData = overlay ? nil : data
      seekID = UUID()
      restartSoftware(at: currentTime)
      try await awaitRestart()
    }
    updateCaption()
  }

  /// Load a second external text track without restarting either output.
  /// The inline view groups this track at the top. Nil removes it.
  public func setSecondarySubtitles(_ data: Data?) async throws {
    try Task.checkCancellation()
    let request = UUID()
    secondaryRequest = request
    if let data {
      guard let id = connection else { throw XVPError.invalidSource }
      let result: Result<[XVPCue], Error>
      do { result = .success(try await XVPCue.parse(data, duration: duration)) } catch {
        result = .failure(error)
      }
      try Task.checkCancellation()
      guard id == connection, request == secondaryRequest else { throw CancellationError() }
      secondaryTrack = CaptionTimeline(try result.get())
    } else {
      secondaryTrack = nil
    }
    updateSecondary()
  }

  func selectSubtitles(_ primary: Int?, second: Int?, delay: TimeInterval) {
    guard software != nil else { return }
    let first = primary.map { Int32(clamping: $0) }
    let other = second.map { Int32(clamping: $0) }
    guard
      first != options.subtitleTrack || other != options.secondSubtitle
        || delay != secondarySubtitleDelay
    else { return }
    if isReversing { takeLocalControl() }
    setSubtitle(first)
    secondarySubtitleDelay = delay
    options.secondSubtitle = other
    options.secondDelay = other == nil ? nil : secondarySubtitleDelay
    seekID = UUID()
    restartSoftware(at: requestedPosition ?? currentTime)
  }

  private func setSubtitle(_ id: Int32?) {
    captionService = nil
    captionServices = []
    options.broadcastCaptions = false
    options.subtitleTrack = id
    external = nil
    externalData = nil
  }

  private func updateSecondary() {
    let embedded = options.secondSubtitle == nil ? nil : software?.secondCaptions
    let timeline = secondaryTrack ?? embedded
    guard timeline != nil || !secondaryCues.isEmpty else { return }
    let cues =
      connection == nil
      ? [] : timeline?.active(at: currentTime - secondarySubtitleDelay) ?? []
    if secondaryCues != cues { secondaryCues = cues }
  }

  private func updateCaption() {
    updateSecondary()
    let time = currentTime - subtitleDelay
    if options.broadcastCaptions, let software {
      let names = software.broadcast.services
      if !names.isEmpty && names != captionServices { captionServices = names }
    }
    let cues: [XVPCue]
    if let captionService, external == nil {
      cues = software?.broadcast.active(captionService, at: time) ?? []
    } else {
      cues = (external ?? software?.captions)?.active(at: time) ?? []
    }
    guard cues != activeCues else { return }
    activeCues = cues
    caption = cues.isEmpty ? nil : cues.map(\.text).joined(separator: "\n")
  }

  /// Reopen at the current position with the requested DASH
  /// preferences. Pass zero to restore automatic video selection.
  public func selectDASH(videoBitrate: UInt64, audioLanguage: String) async throws {
    try Task.checkCancellation()
    guard let dash = media?.dash, software != nil,
      videoBitrate == 0 || dash.levels.contains(where: { $0.bitrate == videoBitrate }),
      audioLanguage.isEmpty || dash.audioLanguages.contains(audioLanguage)
    else { throw XVPError.invalidSource }
    seekID = UUID()
    options.videoBitrate = videoBitrate
    options.audioLanguage = audioLanguage
    restartSoftware(at: currentTime, dashSeek: isLive)
    try await awaitRestart()
  }

  /// Select a mix marked as describing the picture in the requested language.
  /// Pass the exact language code exposed by this inventory, ignoring case.
  /// An absent match leaves the current selection unchanged.
  public func selectAudioDescription(language: String) async throws {
    try Task.checkCancellation()
    guard
      let track = media?.tracks.first(where: {
        $0.kind == .audio && $0.describesVideo == true
          && $0.language.caseInsensitiveCompare(language) == .orderedSame
      })
    else { throw XVPError.invalidSource }
    if !track.selected { try await select(.audio, id: track.id) }
  }

  /// Selecting a demuxed track restarts the input at the current time or live edge.
  public func select(_ kind: XVPTrack.Kind, id: Int32?) async throws {
    try Task.checkCancellation()
    guard let media, media.dash == nil, id != nil || kind == .subtitle,
      kind != .video || (software != nil && !isLive && seekableRange != nil),
      id == nil || media.tracks.contains(where: { $0.kind == kind && $0.id == id })
    else { throw XVPError.invalidSource }
    if let item = output.currentItem {
      let group = try await item.asset.loadMediaSelectionGroup(
        for: kind == .audio ? .audible : .legible)
      try Task.checkCancellation()
      guard let group, item === output.currentItem else { throw CancellationError() }
      if let id, !group.options.indices.contains(Int(id)) { throw XVPError.invalidSource }
      item.select(id.map { group.options[Int($0)] }, in: group)
      let inventory = try await XVPMedia.native(item.asset, item: item)
      guard item === output.currentItem else { throw CancellationError() }
      self.media = inventory
      return
    }
    guard software != nil, options.mode != .progressive else { throw XVPError.seekUnavailable }
    // Only the reader restarts on a track change. AVPlayer selection must
    // leave a pending native seek in charge of clearing requestedPosition.
    if isReversing { takeLocalControl() }
    seekID = UUID()
    if kind == .video {
      options.videoTrack = id
    } else if kind == .audio {
      options.audioTrack = id
    } else {
      setSubtitle(id)
    }
    restartSoftware(at: isLive ? 0 : (requestedPosition ?? currentTime))
    try await awaitRestart()
    // Audio can satisfy transport readiness a pump before the first
    // picture arrives. An angle change needs the new picture as well.
    if kind == .video, let software, let connection {
      try await waitForPicture(software, connection, seekID, requirePause: false)
      guard software.videoFrames > 0 else { throw XVPError.seekUnavailable }
    }
  }

  private func awaitRestart(hint: UInt64? = nil) async throws {
    let id = seekID
    let operation = connection
    // A seek to the very end lands on no sample. The output drains instead
    // of becoming ready, and the seek has still finished.
    while connection == operation && seekID == id && software?.ready == false
      && software?.drained == false
    {
      #if os(macOS)
        if let hint {
          if try await MacSeekSignal.wait(hint, for: readinessDelay),
            let operation, connection == operation, seekID == id, !wantsPlayback,
            software?.ready == false, software?.drained == false
          {
            _ = pump(operation)
          }
          continue
        }
      #endif
      try await Task.sleep(for: readinessDelay)
    }
    try Task.checkCancellation()
    guard connection == operation && seekID == id else {
      if let error { throw error }
      throw CancellationError()
    }
  }

  // MARK: - Session teardown

  /// Wait for retired Rust workers, including outstanding network reads.
  public func shutdown() async throws {
    try await retireWorkers(timeout: nil)
  }

  /// Close immediately and bound the wait for worker cleanup. On timeout
  /// retain file permissions until a subsequent shutdown completes.
  public func shutdown(timeout: Duration) async throws {
    try await retireWorkers(timeout: timeout)
  }

  private func retireWorkers(timeout: Duration?) async throws {
    let start = ContinuousClock.now
    close()
    let ids = retiring + (previewWorker == 0 ? [] : [previewWorker])
    while ids.contains(where: { xvp_apple_v1_finished($0) == 0 }) {
      var interval = Duration.milliseconds(10)
      if let timeout {
        let elapsed = start.duration(to: .now)
        guard timeout > elapsed else { throw XVPError.timedOut }
        interval = min(interval, timeout - elapsed)
      }
      try await Task.sleep(for: interval)
    }
    retiring.removeAll { ids.contains($0) }
  }

  /// Stop playback and request cancellation. Use shutdown to await worker exit.
  public func close() {
    windowCaptions = nil
    gatewayRequest?.cancel()
    gatewayRequest = nil
    network?.cancel()
    network = nil
    takeLocalControl()
    interrupted = false
    playOnOpen = false
    clearLoop()
    emit(.finished(.closed))
    disconnect()
    releaseRenderer()
    media = nil
    secondaryRequest = UUID()
    secondaryTrack = nil
    secondaryCues = []
    secondarySubtitleDelay = 0
    external = nil
    externalData = nil
    captionService = nil
    captionServices = []
    options = .init()
    calibration = nil
    bearer = nil
    releaseGateway()
    progress = .init()
    requestedPosition = nil
    complete(.failure(CancellationError()))
    session = nil
    previewTrack = nil
    previewRevision = UUID()
    source = nil
    let cleanup = managedAsset?.onClose
    managedAsset = nil
    alternatives = []
    endpointIndex = 0
    currentTime = 0
    duration = nil
    error = nil
    isLive = false
    wantsPlayback = false
    reconnectAttempts = 0
    state = .idle
    cleanup?()
  }

  /// Rust keeps a stream through an outage and opens it once there is a network.
  func setNetwork(isAway: Bool) {
    let event: XVPEvent = isAway ? .networkLost : .networkBack
    // Anybody else only needs to know, and what an opening source plays is not decided yet.
    guard state == .reconnecting else {
      _ = session?.send(event, position: requestedPosition ?? currentTime)
      return
    }
    send(event)
  }

  private func complete(_ result: Result<Void, Error>) {
    let pending = opening
    opening = nil
    pending?.resume(with: result)
  }

  // MARK: - Rust transport commands

  private func send(_ event: XVPEvent, failure: XVPError? = nil, status: UInt16 = 0) {
    guard let session, state != .failed else { return }
    // Rust accepts play/pause once the first output is ready. Until then,
    // the latest user or audio-session request replaces the autoplay default.
    // A pause after readiness but before open resumes must also cancel it.
    if event == .play || event == .pause {
      playOnOpen = opening != nil && event == .play
      if opening != nil {
        wantsPlayback = playOnOpen
        return
      }
    }
    if event == .play && !wantsPlayback { session.record(.play) }
    if opening != nil && (event == .ready || event == .live) { session.record(.ready) }
    // A pending seek target is where playback continues after a reconnect.
    let change = session.send(event, position: requestedPosition ?? currentTime, status: status)
    let (previous, wanted) = (state, wantsPlayback)
    state = State(rawValue: change.state) ?? .failed
    wantsPlayback = opening != nil && state == .reconnecting ? playOnOpen : change.requested != 0
    isLive = change.live != 0
    if !isLive || change.action == .pause { stopCatchUp() }
    reconnectAttempts = Int(change.attempts)
    if state != previous {
      emit(.state(state))
      picture?.update()
    }
    if state == .ended && previous != .ended {
      hasWatched = wanted
      watchdog?.cancel()
      watchdog = nil
      emit(.finished(.ended))
    }
    switch change.action {
    case .none: break
    case .play:
      if let software {
        if software.needsAudioRefill, let id = connection {
          seekSoftware(to: software.position, connection: id)
        } else if software.ready {
          software.setRate(output.defaultRate)
          if event == .play, let id = connection { wakeRenderer(id) }
        }
      } else {
        if output.timeControlStatus != .playing { output.play() }
        monitorNativeClock()
      }
    case .pause:
      stopDisplayPump()
      watchdog?.cancel()
      watchdog = nil
      software?.setRate(0)
      output.pause()
    case .open:
      // This can come before its retry, or while an old connection is still there.
      if connection != nil || retry != nil || pathRetry != nil {
        disconnect(keepingSurface: true)
      }
      if !alternatives.isEmpty {
        let next = session.endpoint
        if next > endpointIndex && alternatives.indices.contains(next - 1) {
          source = .url(alternatives[next - 1])
          endpointIndex = next
        }
      }
      let resume = session.resume
      currentTime = resume
      connect(UUID(), at: resume)
    case .disconnect: disconnect(keepingSurface: true)
    case .resetOutput:
      if software != nil {
        resetSampleOutput()
      } else if canFallbackToReader {
        emit(.fallback)
        useSoftware = true
        restartSoftware(at: currentTime)
      } else {
        emit(.outputReset)
        output.playImmediately(atRate: output.defaultRate)
      }
    case .wait:
      disconnect(keepingSurface: true)
      if waitsForNetworkRecovery, let url = source?.url, !url.isFileURL {
        pathRetry = PathRetry(delay: change.delay_ms) { [weak self] in
          self?.pathRetry = nil
          self?.send(.retry)
        }
        break
      }
      retry = Task { [weak self] in
        do { try await Task.sleep(for: .milliseconds(change.delay_ms)) } catch { return }
        self?.send(.retry)
      }
    case .fail, .exhausted:
      playOnOpen = false
      clearLoop()
      let reason: XVPError =
        change.action == .exhausted
        ? .retryLimitReached : failure ?? .playbackFailed(code: 0)
      error = reason
      emit(.finished(.failed(reason)))
      disconnect()
      let cleanup = managedAsset?.onClose
      managedAsset = nil
      releaseGateway()
      releaseRenderer()
      complete(.failure(reason))
      cleanup?()
    }
  }
}

// Every callback rechecks its connection on the main actor. An invalidated
// observer can still have a queued delivery after a seek or source change.
extension XVPPlayer {
  private func armDeadline(_ id: UUID) {
    guard let session else { return }
    deadline?.cancel()
    let timeout = session.send(.snapshot, position: 0).timeout_ms
    deadline = Task { [weak self] in
      do { try await Task.sleep(for: .milliseconds(timeout)) } catch { return }
      guard self?.connection == id else { return }
      self?.send(.failed, failure: .timedOut)
    }
  }

  private func connect(_ id: UUID, at target: Double = 0, dashSeek: Bool = false) {
    guard let source, session != nil else { return }
    connection = id
    armDeadline(id)
    if useSoftware {
      let renderer = self.renderer ?? SoftwareOutput()
      self.renderer = renderer
      renderer.layer.videoGravity = videoSizing.gravity
      renderer.volume = volume
      #if os(macOS)
        if let selectedAudioOutput { renderer.pinAudioOutput(selectedAudioOutput.uid) }
      #endif
      progress = .init()
      renderer.isMuted = isMuted
      var config = options
      config.audioDelay = correctedDelay(options.audioDelay)
      config.dashSeek = dashSeek
      bearer?.configure(&config)
      renderer.start(
        source, at: target, options: config, document: externalData, delay: subtitleDelay,
        prepare: prepareRequest)
      renderer.bearer = bearer
      renderer.pictureOutput = secondaryPictures
      renderer.windowCaptions = windowCaptions
      software = renderer
      wakeRenderer(id)
      return
    }
    guard let url = source.url else {
      send(.failed, failure: .invalidSource)
      return
    }
    let item: AVPlayerItem
    if let managedAsset {
      guard managedAsset.registered else {
        send(.rejected, failure: .invalidSource)
        return
      }
      item = AVPlayerItem(asset: managedAsset.asset)
    } else {
      item = AVPlayerItem(url: url)
    }
    item.preferredPeakBitRate = Double(options.maximumBitrate)
    attachTitles(to: item)
    observations = [
      output.observe(
        \.isOutputObscuredDueToInsufficientExternalProtection, options: [.initial, .new]
      ) {
        [weak self] _, _ in
        Task { @MainActor in
          guard let self, self.connection == id, self.software == nil else { return }
          self.isOutputObscured = self.output.isOutputObscuredDueToInsufficientExternalProtection
        }
      },
      item.observe(\.status, options: [.initial, .new]) { [weak self] _, _ in
        Task { @MainActor in self?.itemChanged(id) }
      },
      item.observe(\.duration, options: [.new]) { [weak self] _, _ in
        Task { @MainActor in self?.itemChanged(id) }
      },
      item.observe(\.seekableTimeRanges, options: [.initial, .new]) { [weak self] _, _ in
        Task { @MainActor in
          guard let self, self.connection == id, let item = self.output.currentItem else { return }
          self.observeWindow(item)
        }
      },
      item.observe(\.loadedTimeRanges, options: [.initial, .new]) { [weak self] _, _ in
        Task { @MainActor in
          guard let self, self.connection == id, let item = self.output.currentItem else { return }
          let ranges = PresentationSpans.native(item.loadedTimeRanges)
          if ranges != self.nativeBuffer { self.nativeBuffer = ranges }
        }
      },
      output.observe(\.timeControlStatus, options: [.new]) { [weak self] _, _ in
        Task { @MainActor in self?.transportChanged(id) }
      },
      output.observe(\.rate, options: [.new]) { [weak self] _, _ in
        Task { @MainActor in self?.transportChanged(id) }
      },
    ]
    observations.append(
      output.observe(\.isExternalPlaybackActive, options: [.initial, .new]) { [weak self] _, _ in
        Task { @MainActor in
          guard let self, self.connection == id, self.software == nil else { return }
          self.isVideoPlayingExternally = self.output.isExternalPlaybackActive
        }
      })
    let center = NotificationCenter.default
    notifications = [
      // AVKit and the system remote can change a track without going
      // through select(_:id:). Keep the host inventory in sync while paused.
      center.addObserver(
        forName: AVPlayerItem.mediaSelectionDidChangeNotification, object: item, queue: .main
      ) {
        [weak self, source = ObjectIdentifier(item)] _ in
        Task { @MainActor in
          guard let self, self.connection == id, let current = self.output.currentItem,
            ObjectIdentifier(current) == source, current.status == .readyToPlay
          else { return }
          self.refreshNativeMedia(current, connection: id)
        }
      },
      center.addObserver(
        forName: AVPlayerItem.didPlayToEndTimeNotification, object: item, queue: .main
      ) {
        [weak self] _ in
        Task { @MainActor in await self?.nativeEnded(id) }
      },
      center.addObserver(
        forName: AVPlayerItem.failedToPlayToEndTimeNotification, object: item, queue: .main
      ) {
        [weak self] notification in
        let error = notification.userInfo?[AVPlayerItemFailedToPlayToEndTimeErrorKey] as? NSError
        let code = error?.code
        let transport = error?.isTransportFailure ?? false
        Task { @MainActor in self?.failed(id, code: code, transport: transport) }
      },
    ]
    timeObserver = output.addPeriodicTimeObserver(
      forInterval: CMTime(value: 1, timescale: 4), queue: .main
    ) { [weak self] _ in
      MainActor.assumeIsolated {
        guard self?.connection == id else { return }
        self?.updatePosition()
        self?.followLiveEdge()
        // A seek or a busy main queue may skip the boundary callback.
        if let self, let loop = self.loopRange, self.currentTime >= loop.upperBound {
          Task { @MainActor [weak self] in await self?.wrapNativeSection(id) }
        }
      }
    }
    if target > 0 || requestedPosition != nil {
      // The old seek belonged to the retired item. This is a separate
      // restore, which a newer seek or connection can supersede.
      seekID = UUID()
      let operation = seekID
      let queued = requestedPosition
      requestedPosition = target
      item.seek(
        to: CMTime(seconds: target, preferredTimescale: 1_000_000_000), toleranceBefore: .zero,
        toleranceAfter: .zero
      ) { [weak self] finished in
        Task { @MainActor in
          guard let self, self.connection == id, self.seekID == operation else { return }
          self.requestedPosition = nil
          // AVKit controls can also interrupt a seek. Let the item observers
          // classify actual failures without charging a retry for a scrub.
          if finished {
            self.updatePosition()
            if let queued { self.emit(.seeked(requested: queued, landed: self.currentTime)) }
          }
        }
      }
    }
    output.replaceCurrentItem(with: item)
  }

  // MARK: - Sample buffer output

  /// Discard the synchronizer as well as its renderers after media services
  /// invalidate them. The host remains responsible for audio-session activation.
  func resetSampleOutput() {
    calibration = nil
    guard software != nil, opening == nil, connection != nil, state != .ended else { return }
    let position = isLive ? 0 : (requestedPosition ?? currentTime)
    releaseRenderer()
    emit(.outputReset)
    restartSoftware(at: position)
  }

  private func releaseRenderer() {
    picture?.invalidate()
    picture = nil
    renderer?.stop()
    #if os(tvOS)
      renderer?.displayProfile.reset()
    #endif
    retiring = retiring.filter { xvp_apple_v1_finished($0) == 0 } + (renderer?.retiring ?? [])
    renderer = nil
  }

  private func seekSoftware(
    to position: Double, connection id: UUID, reverse: Bool = false, hint: UInt64? = nil
  ) {
    if software?.seek(to: position, reverse: reverse, hint: hint) == true {
      requestedPosition = position
      caption = nil
      activeCues = []
      secondaryCues = []
      progress = .init()
      if wantsPlayback { send(.waiting) }
      armDeadline(id)
      wakeRenderer(id)
    } else {
      restartSoftware(at: position, dashSeek: isLive)
    }
  }

  private func restartSoftware(at target: Double, dashSeek: Bool = false) {
    disconnect()
    requestedPosition = target
    send(.repositioned)
    if wantsPlayback { send(.waiting) }
    connect(UUID(), at: target, dashSeek: dashSeek)
  }

  // The renderer and the caller awaiting a seek both sleep independently.
  // Share one short deadline so neither adds a full tick to a fast local
  // decode, and a slow source returns to its normal cadence after 30 ms.
  private var readinessDelay: Duration {
    if ContinuousClock.now < initialPollDeadline { return .milliseconds(2) }
    return .milliseconds(10)
  }

  // An idle, paused player polls infrequently. Play and seek should not
  // inherit the remaining sleep. Keep exactly one timer for the connection.
  private func wakeRenderer(_ id: UUID) {
    softwareTask?.cancel()
    #if os(macOS) || os(tvOS)
      if software?.ready == false { initialPollDeadline = .now + .milliseconds(30) }
    #else
      if software?.reverseOnly == true { initialPollDeadline = .now + .milliseconds(30) }
    #endif
    softwareTask = Task { [weak self] in
      while !Task.isCancelled {
        guard let delay = self?.serviceOutput(id) else { return }
        do { try await Task.sleep(for: delay) } catch { return }
      }
    }
  }

  private func serviceOutput(_ id: UUID) -> Duration? {
    guard connection == id, let software else { return nil }
    let moved = displayPump?.host !== software.layer.superlayer
    let hint =
      prefersMatchingDisplayRate
      ? XVPDisplayTiming.preference(software.sourceFPS, speed: preferredRate) : nil
    let needsLink = software.highFrameRate || hint != nil
    #if os(iOS)
      let changedHost = moved || displayPump?.followsScene == false
    #else
      let changedHost = moved
    #endif
    if wantsPlayback && needsLink && software.layer.superlayer != nil {
      if changedHost {
        stopDisplayPump()
        displayPump = DisplayPump(layer: software.layer) { [weak self] in
          guard let self, self.connection == id else { return }
          if self.pump(id) == nil && self.connection == id { self.stopDisplayPump() }
        }
      }
      displayPump?.setHint(source: software.sourceFPS, preferred: hint)
    } else {
      stopDisplayPump()
    }
    // A 60 Hz callback or a 10 ms timer can starve the four-sample
    // handoff at 120 fps, including a 60 fps movie played at twice speed.
    #if os(macOS)
      let fast =
        wantsPlayback && software.highFrameRate
        && software.frameInterval < Double(preferredRate) / 90
    #else
      let fast = displayPump != nil && software.highFrameRate && software.frameInterval < 1 / 90
    #endif
    if fast {
      guard let delay = pump(id) else { return nil }
      return min(delay, .milliseconds(5))
    }
    if let last = displayPump?.lastTick, last.duration(to: .now) < .milliseconds(24) {
      return .milliseconds(24)
    }
    return pump(id)
  }

  private func stopDisplayPump() {
    displayPump?.stop()
    displayPump = nil
  }

  private func pump(_ id: UUID, stepping: Bool = false) -> Duration? {
    guard connection == id, let software else { return nil }
    software.prefersLiveDASHReserve = prefersLiveDASHReserve
    #if os(macOS) || os(tvOS)
      software.prefersPictureReserve = prefersPictureReserve
    #endif
    software.measuresCadence = prefersMatchingDisplayRate
    let event = software.pump(
      until: wantsPlayback ? loopRange?.upperBound : nil, stepping: stepping)
    if let batch = software.takeEvents() { timedEvents = batch }
    if let current = software.takeInventory() {
      media = current
      if isLive, !current.live, current.dash != nil, let length = current.duration, length > 0 {
        duration = length
        send(.broadcastFinished)
      }
      picture?.update()
    }
    let firstDisplay = !progress.displayReady && software.progress.displayReady
    let submitted =
      progress.videoFrames != software.videoFrames || progress.audioBuffers != software.audioBuffers
    if firstDisplay || submitted { progress = software.progress }
    if firstDisplay { emit(.displayReady) }
    switch event {
    case .idle: break
    case .ready(let length, let live):
      deadline?.cancel()
      deadline = nil
      duration = length > 0 && !live ? length : nil
      if live, let landed = software.landed { currentTime = max(0, landed) }
      if let requestedPosition, let landed = software.landed {
        self.requestedPosition = nil
        currentTime = max(0, landed)
        emit(.seeked(requested: requestedPosition, landed: currentTime))
      }
      send(live ? .live : .ready)
      if live, seekableRange == nil, options.mode != .progressive { send(.broadcastJoined) }
      if wantsPlayback && state != .playing {
        software.setRate(output.defaultRate)
      }
      complete(.success(()))
    case .native(let url):
      nowPlaying?.stop()
      disconnect()
      releaseRenderer()
      // Rust identified an HLS manifest by its contents or a channel entry.
      // Sending it back to the reader would repeat this handoff indefinitely.
      nativeHLS = true
      useSoftware = false
      source = .url(url)
      connect(id)
      return nil
    case .failed(let code):
      sampleFailed(code, output: software, connection: id)
      return nil
    case .ended:
      if let loopRange, wantsPlayback, let landed = software.landed, landed < loopRange.upperBound {
        seekID = UUID()
        seekSoftware(to: loopRange.lowerBound, connection: id)
        return connection == id ? .zero : nil
      }
      clearLoop()
      stopDisplayPump()
      deadline?.cancel()
      deadline = nil
      software.retire()
      softwareTask?.cancel()
      software.setRate(0)
      currentTime = software.position
      // A seek to the very end lands on no sample and ends at once.
      if let requested = requestedPosition {
        requestedPosition = nil
        emit(.seeked(requested: requested, landed: currentTime))
      }
      send(.ended)
      complete(.success(()))
      return nil
    }
    guard connection == id else { return nil }
    if wantsPlayback {
      let position = software.position
      if software.buffering {
        if state == .playing {
          currentTime = position
          send(.waiting)
        }
      } else if software.ready && state == .buffering && position > (software.landed ?? 0) + 0.005 {
        send(.playing)
      }
      if software.ready && abs(position - currentTime) >= 0.1 { currentTime = position }
      if software.ready, ContinuousClock.now >= nextProgressCheck {
        nextProgressCheck = .now + .milliseconds(500)
        send(software.hasQueuedMedia ? .outputTick : .tick, failure: .timedOut)
        guard connection == id else { return nil }
      }
    }
    if let next = software.takeTitle() { radioTitle = next.isEmpty ? nil : next }
    if software.ready { updateCaption() }
    // The Rust handoff holds only four samples. Continue filling promptly
    // while making progress. A blocked source keeps the normal sleep.
    if submitted && software.buffering { return .milliseconds(1) }
    if software.awaitsPicture { return .milliseconds(2) }
    if !software.ready { return readinessDelay }
    return wantsPlayback ? .milliseconds(10) : .milliseconds(80)
  }

  // Keep the output identity as well as the connection. When opening, a
  // hardware retry preserves the awaited connection but replaces the renderer.
  func sampleFailed(_ code: Int, output: SoftwareOutput, connection id: UUID) {
    guard connection == id, software === output else { return }
    // A renderer accepting the first PCM buffer completes open(). A delayed
    // H.264 or HEVC picture can still fail before video has started. Retry
    // once, preserving playback intent without charging a transport retry.
    let waitingForPicture =
      output.videoFrames == 0
      && output.inventory?.tracks.contains {
        $0.kind == .video && $0.selected && ($0.codec == "h264" || $0.codec == "hevc")
      } == true
    // A later failure must be specific to the hardware path. Never
    // restart ordinary damaged media or rewind sequential playback.
    let initialFailure = (code == -4 || code == -6) && (opening != nil || waitingForPicture)
    let hardwareLost = code == -21 && (opening != nil || options.mode != .progressive)
    if options.hardware && (initialFailure || hardwareLost) {
      options.hardware = false
      emit(.fallback)
      let initial = opening != nil
      let outstanding = requestedPosition
      let target =
        outstanding ?? (initial || isLive || options.mode == .progressive ? 0 : output.position)
      disconnect()
      // Whoever watches a broadcast keeps the layer, because the small window of the system
      // may have it.
      if initial || !isLive { releaseRenderer() }
      requestedPosition = outstanding
      if !initial {
        send(.repositioned)
        if wantsPlayback { send(.waiting) }
      }
      connect(
        initial || outstanding != nil ? id : UUID(), at: target,
        dashSeek: isLive && outstanding != nil)
      return
    }
    if code == -6 && opening == nil {
      send(.outputFailed, failure: .playbackFailed(code: code))
      return
    }
    // Rust tells a lost connection, which reopens at the playhead, from
    // media the reader cannot play.
    send(
      xvp_apple_v1_failure(Int32(clamping: code)), failure: .playbackFailed(code: code),
      status: UInt16(exactly: code) ?? 0)
  }

  // MARK: - Native playback

  private func refreshNativeMedia(_ item: AVPlayerItem, connection id: UUID) {
    metadataTask?.cancel()
    metadataTask = Task { [weak self] in
      guard let media = try? await XVPMedia.native(item.asset, item: item),
        !Task.isCancelled, let self, self.connection == id, self.output.currentItem === item
      else { return }
      self.media = media
    }
  }

  // An HLS DVR window can move while the clock is paused. Publish only
  // actual range changes so the timeline doesn't depend on a playhead tick.
  private func observeWindow(_ item: AVPlayerItem) {
    let updated = item.seekableTimeRanges.last.flatMap { value -> ClosedRange<Double>? in
      let range = value.timeRangeValue
      let start = range.start.seconds
      let end = range.end.seconds
      guard start.isFinite, end.isFinite, start < end else { return nil }
      return start...end
    }
    if updated != nativeWindow { nativeWindow = updated }
    if updated == nil { stopCatchUp() }
  }

  private func updatePosition() {
    let seconds = output.currentTime().seconds
    if seconds.isFinite {
      currentTime = max(seconds, 0)
      updateCaption()
    }
  }

  private func itemChanged(_ id: UUID) {
    guard connection == id, let item = output.currentItem else { return }
    switch item.status {
    case .readyToPlay:
      // AVPlayer can report readiness with an unsupported track disabled
      // (for example, MP3 in an otherwise playable MP4), or enabled but
      // undecodable (for example, AV1 without a hardware decoder).
      if canFallbackToReader, opening != nil,
        let ext = source?.url?.pathExtension.lowercased(), ["mp4", "mov", "m4v"].contains(ext)
      {
        let enabled = item.tracks.filter(\.isEnabled).compactMap(\.assetTrack)
        let active = enabled.map(\.mediaType)
        if !active.contains(.audio) || !active.contains(.video) {
          disconnect()
          emit(.fallback)
          useSoftware = true
          connect(id)
          return
        }
        if decodable != id {
          decodableTask?.cancel()
          decodableTask = Task { [weak self] in
            var playable = true
            for track in enabled where track.mediaType == .audio || track.mediaType == .video {
              if (try? await track.load(.isDecodable)) == false { playable = false }
            }
            guard !Task.isCancelled, let self, self.connection == id,
              self.output.currentItem === item, self.opening != nil
            else { return }
            if playable {
              self.decodable = id
              self.itemChanged(id)
            } else {
              self.disconnect()
              self.emit(.fallback)
              self.useSoftware = true
              self.connect(id)
            }
          }
          return
        }
      }
      deadline?.cancel()
      deadline = nil
      if metadataTask == nil { refreshNativeMedia(item, connection: id) }
      observeWindow(item)
      observeDuration(item)
      send(item.duration.isIndefinite ? .live : .ready)
      complete(.success(()))
    case .failed: failed(id)
    default: break
    }
  }

  private func failed(_ id: UUID, code: Int? = nil, transport: Bool = false) {
    guard connection == id, let item = output.currentItem else { return }
    let last = item.errorLog()?.events.last
    let status = last?.errorStatusCode ?? 0
    if canFallbackToReader, opening != nil, !isLive, ![401, 403, 404].contains(status) {
      disconnect()
      emit(.fallback)
      useSoftware = true
      connect(id)
      return
    }
    let reason = code ?? (item.error as NSError?)?.code ?? status
    // An HTTP status or a URL loading error is a lost source. Anything else
    // is media the system player rejected. Playback goes on behind it.
    let lost =
      transport || status != 0 || last?.errorDomain == NSURLErrorDomain
      || item.error?.isTransportFailure == true
    send(
      lost ? .failed : .rejected, failure: .playbackFailed(code: reason),
      status: UInt16(exactly: status) ?? 0)
  }

  // An EVENT playlist can gain an end marker without changing the item.
  // Readiness alone deliberately cannot reclassify an active Rust session.
  private func observeDuration(_ item: AVPlayerItem) {
    let seconds = item.duration.seconds
    duration = seconds.isFinite && seconds >= 0 ? seconds : nil
    if isLive, let duration, duration > 0 { send(.broadcastFinished) }
  }

  private var atNativeEnd: Bool {
    guard let duration else { return false }
    return output.currentTime().seconds >= duration - 0.001
  }

  private func nativeEnded(_ id: UUID) async {
    guard connection == id, requestedPosition == nil else { return }
    // The boundary can finish its seek before the old end notification
    // arrives. Even if the host cleared the loop, that end was consumed.
    if nativeEndSeek != nil && !atNativeEnd { return }
    // Notification delivery and duration observation have no fixed ordering.
    if isLive, let item = output.currentItem { observeDuration(item) }
    updatePosition()
    if loopRange != nil {
      await wrapNativeSection(id, ended: true)
    } else {
      send(.ended)
    }
  }

  private func wrapNativeSection(_ id: UUID, ended: Bool = false) async {
    guard connection == id, let loopRange, wantsPlayback, requestedPosition == nil,
      ended || !atNativeEnd,
      output.currentTime().seconds >= loopRange.upperBound - 0.001
    else { return }
    do {
      try await navigate(.time, loopRange.lowerBound, returningFromEnd: atNativeEnd)
    } catch {
      guard connection == id, requestedPosition == nil, self.loopRange == loopRange else { return }
      clearLoop()
      pause()
    }
  }

  private func transportChanged(_ id: UUID) {
    guard connection == id, output.currentItem?.status == .readyToPlay else { return }
    // At EOF AVPlayer can temporarily report .paused with a requested rate
    // of 1 after the return seek, or .playing with a rate of 0 after pause.
    // Infer native control intent only when the two observations agree.
    // Observe both so either one can be the last to settle.
    switch output.timeControlStatus {
    case .playing:
      guard output.rate != 0 else { return }
      updatePosition()
      // AVKit controls can start playback outside the SDK. Only infer intent
      // from the active player's current status, never a delayed sample event.
      if !wantsPlayback {
        takeLocalControl()
        send(.play)
      }
      send(.playing)
      monitorNativeClock()
    case .paused:
      guard output.rate == 0, opening == nil, wantsPlayback else { return }
      // EOF also pauses AVPlayer. Its KVO callback can run before the end
      // notification or during the wrap, even after clearLoop(). An explicit
      // pause still clears wantsPlayback immediately and prevents a restart.
      if requestedPosition != nil && nativeEndSeek == seekID { return }
      if atNativeEnd { return }
      pause()
    case .waitingToPlayAtSpecifiedRate:
      if output.rate != 0 {
        followLiveEdge()
        send(.waiting)
      }
    @unknown default: break
    }
  }

  /// Use a separate clock because AVPlayer time observers stop during a stall.
  /// A local file has no network buffer to refill. Remote VOD may legitimately
  /// wait for a transfer and live streams have their own reconnect policy.
  private func monitorNativeClock() {
    let localFile = source?.url?.isFileURL == true && duration != nil && !nativeHLS
    // Healthy progress after a network retry resets the finite stream's
    // backoff. Only a local file can trigger the output watchdog here.
    guard watchdog == nil, let id = connection, isLive || localFile || reconnectAttempts > 0 else {
      return
    }
    watchdog = Task { [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: .milliseconds(500)) } catch { return }
        guard let self, connection == id, wantsPlayback else { return }
        if isLive || !localFile || requestedPosition != nil {
          send(.tick)
        } else {
          let last = currentTime
          updatePosition()
          if state == .buffering && currentTime > last { send(.playing) }
          send(.outputTick, failure: .timedOut)
        }
      }
    }
  }

  // A retry retires the decoder but keeps the layer attached to both
  // SwiftUI and PiP. A terminal failure or source change releases both.
  // MARK: - Connection teardown

  private func disconnect(keepingSurface: Bool = false) {
    stopCatchUp()
    if reverseID != nil { reverseID = nil }
    cancelPreview()
    removeLoopObserver()
    nativeEndSeek = nil
    // Rust has already recorded the resume point for a finite retry. The
    // retired AVPlayerItem's seek completion can no longer clear its target.
    // Pausing during backoff has no item to retire. A seek queued after
    // disconnect still belongs to the next reader, including a seek to zero.
    if !keepingSurface || (connection != nil && software == nil) { requestedPosition = nil }
    connection = nil
    media = nil
    attachTitles(to: nil)
    radioTitle = nil
    timedEvents = []
    metadataTask?.cancel()
    metadataTask = nil
    decodableTask?.cancel()
    decodableTask = nil
    decodable = nil
    caption = nil
    activeCues = []
    secondaryCues = []
    stopDisplayPump()
    softwareTask?.cancel()
    softwareTask = nil
    software?.stop()
    if !keepingSurface { software = nil }
    deadline?.cancel()
    pathRetry?.cancel()
    pathRetry = nil
    retry?.cancel()
    watchdog?.cancel()
    deadline = nil
    retry = nil
    watchdog = nil
    observations.removeAll()
    isOutputObscured = false
    isVideoPlayingExternally = false
    nativeBuffer = []
    nativeWindow = nil
    for token in notifications { NotificationCenter.default.removeObserver(token) }
    notifications.removeAll()
    if let timeObserver { output.removeTimeObserver(timeObserver) }
    timeObserver = nil
    output.currentItem?.cancelPendingSeeks()
    output.pause()
    output.replaceCurrentItem(with: nil)
  }
}

/// Only the host registers and retires a recipient. Registering an asset twice
/// or registering it after loading has begun can raise an Objective-C exception.
@MainActor struct ManagedAsset {
  let asset: AVURLAsset
  let keys: AVContentKeySession?
  let onClose: (@MainActor () -> Void)?
  /// An asset that needs nobody to load it, such as a download.
  var isPlain = false

  var registered: Bool {
    guard let keys else { return isPlain || asset.resourceLoader.delegate != nil }
    return keys.delegate != nil && keys.contentKeyRecipients.contains { $0 === asset }
  }
}

extension XVPPlayer {
  /// Open an asset configured by the host. Pass its content key session,
  /// or omit the session for an asset with an app resource loader delegate.
  /// The app retains the delegate and handles requests, renewal, persistence
  /// and session expiry. This does not require the stream to be encrypted.
  /// The asset stays on AVPlayer across retries. XVP disables frame extraction.
  /// Once accepted, onClose runs once after detaching this source on failure,
  /// cancellation, replacement or close. Finish any outstanding loader requests
  /// there. Do not retain the player in that closure.
  public func openManagedAsset(
    _ asset: AVURLAsset, using keys: AVContentKeySession? = nil, autoplay: Bool = false,
    onClose: (@MainActor () -> Void)? = nil
  ) async throws {
    try await open(
      ManagedAsset(asset: asset, keys: keys, onClose: onClose), autoplay: autoplay,
      options: .init())
  }

  /// Open an asset of ``MediaSource``, which may need no help from the application.
  func open(
    _ asset: AVURLAsset, keys: AVContentKeySession?, autoplay: Bool, maximumBitrate: UInt64
  ) async throws {
    var options = XVPOptions()
    options.maximumBitrate = maximumBitrate
    try await open(
      ManagedAsset(asset: asset, keys: keys, onClose: nil, isPlain: keys == nil),
      autoplay: autoplay, options: options)
  }

  private func open(_ source: ManagedAsset, autoplay: Bool, options: XVPOptions) async throws {
    let url = source.asset.url
    guard source.registered,
      url.user == nil, url.password == nil, url.fragment == nil,
      url.scheme?.lowercased() == "https"
        || (url.scheme?.lowercased() == "http" && url.host == "127.0.0.1")
        || (url.isFileURL && url.host?.isEmpty != false)
    else { throw XVPError.invalidSource }
    try await begin(.url(url), autoplay: autoplay, decoding: .native, options: options) {
      managedAsset = source
    }
  }
}
