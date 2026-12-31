import AVFoundation
import Observation
import Synchronization
import XVPBridge

/// Plays video and audio.
///
///     struct Movie: View {
///       @State private var player = Player()
///
///       var body: some View {
///         PlayerView(player)
///           .task { try? await player.open(url, autoplay: true) }
///       }
///     }
///
/// Every property can be observed, except where it says otherwise. A player plays one
/// source at a time, and any number of players can play side by side.
@MainActor @Observable
public final class Player {
  // MARK: What it does

  /// What the player is doing.
  public var status: PlaybackStatus {
    if let failure { return .failed(failure) }
    let status = second?.status(isPlaying: isPlaying) ?? route?.status ?? .idle
    // Another route goes on after this one.
    if case .failed = status, opening?.standsIn == true { return .loading }
    return status
  }

  /// Whether the player plays, or will as soon as it can. It stays true while media is on
  /// its way, so a button that shows it does not flicker.
  public private(set) var isPlaying = false {
    didSet {
      guard isPlaying, !oldValue else { return }
      claimsControls = true
      viewing.wish()
    }
  }

  /// The position, several times a second.
  public let clock = PlaybackClock()

  /// The position exactly now, in seconds. This is not observed. Views read ``clock``.
  public var currentTime: TimeInterval {
    if let seekTarget { return seekTarget }
    // Until the source has a position, the outputs are still where the last one was.
    guard hasStarted, let position = route?.position, position.isFinite else { return clock.time }
    return position
  }

  /// Where the last seek goes, until it gets there.
  public private(set) var seekTarget: TimeInterval?

  /// Where a viewer can go. Nil until the source says, and for a broadcast that keeps nothing
  /// of what was on.
  public var timeline: MediaTimeline? { route?.timeline }

  /// Length in seconds. Nil for a live stream, and until the source says.
  public var duration: TimeInterval? { timeline?.duration }

  /// Whether the source goes on while it is watched.
  public var isLive: Bool { route?.isLive ?? false }

  /// The stretches that can be shown without the network, in seconds.
  public var bufferedRanges: [Range<TimeInterval>] { route?.buffered ?? [] }

  /// The size of the picture as a viewer sees it. Nil until it is known, and for sound.
  public var pictureSize: CGSize? { route?.pictureSize }

  /// What the source says about itself.
  public var info: MediaInfo { route?.info ?? MediaInfo() }

  /// Which player does the work now.
  public var activeRoute: PlaybackRoute? { route?.kind }

  /// Why the first choice of route could not play this source, if it could not.
  public private(set) var routeFailure: PlaybackError?

  /// The player behind ``PlaybackRoute/reader`` and ``PlaybackRoute/system``, with its tools
  /// for sound and picture. Nil while the engine plays.
  public var classic: XVPPlayer? { (route as? ClassicRoute)?.player }

  /// Whether another screen has the picture, such as a television over AirPlay. A view shows
  /// only a note about that. Needs ``PlaybackRoute/system``, which
  /// ``PlaybackOptions/playsVideoOverAirPlay`` turns to by itself.
  public var isPlayingExternally: Bool { classic?.isVideoPlayingExternally == true }

  // MARK: What an application sets

  /// Speed from 0.25 to 4. It stays when another source opens.
  public var rate: Double = 1 {
    didSet {
      let valid = rate.isFinite ? min(max(rate, 0.25), 4) : oldValue
      if rate != valid { rate = valid }
      if rate != oldValue {
        for route in routes { route.setRate(rate) }
        updateSystem()
      }
    }
  }

  /// From 0 to 1. The volume of the device comes on top.
  public var volume: Float = 1 {
    didSet {
      let valid = volume.isFinite ? min(max(volume, 0), 1) : oldValue
      if volume != valid { volume = valid }
      passVolume()
    }
  }

  /// Play without sound. ``volume`` keeps its value. It stays when another source opens.
  public var isMuted = false {
    didSet { passVolume() }
  }

  /// Gains for ten bands of the sound. Nil and ``XVPEqualizer/flat`` change nothing. It
  /// stays when another source opens.
  ///
  /// The engine changes AAC sound directly. For other formats the reader can take over
  /// at the same position with the same tracks. See ``canChangeSound``.
  public var equalizer: XVPEqualizer? {
    didSet {
      if equalizer == .flat { equalizer = nil }
      if equalizer != oldValue { changeSound() }
    }
  }

  /// Positive values play the sound later, negative values earlier. The limit is 0.2 s
  /// unless the local file allows extended delay. Larger adjustments use the reader.
  /// A correction outside the next source's range resets when that source opens.
  public var audioDelay: TimeInterval = 0 {
    didSet {
      let limit = audioDelayLimit
      let valid = audioDelay.isFinite ? min(max(audioDelay, -limit), limit) : oldValue
      if audioDelay != valid { audioDelay = valid }
      if audioDelay != oldValue { delaySound() }
    }
  }

  private var audioDelayLimit: TimeInterval {
    guard canChangeSound, let opening else { return 0.2 }
    return opening.options.processing.audioDelayLimit(for: opening.source.url)
  }

  private var needsSoundReader: Bool { equalizer != nil || abs(audioDelay) > 0.2 }

  /// Whether ``audioDelay`` works for the source that is open. Only ``PlaybackRoute/system``
  /// cannot do it, and some live streams of ``PlaybackRoute/reader``.
  public var canDelayAudio: Bool { route is EngineRoute || canChangeSound }

  /// Whether ``equalizer`` works for the source that is open. A source that cannot do it plays
  /// without it, and it counts again for the next one.
  ///
  /// The engine can change mono and stereo AAC-LC in MP4 and HLS. For other sources
  /// it can take a try with the reader to know. AVPlayer cannot change the sound.
  public private(set) var canChangeSound = true {
    didSet {
      // A reader can decline a file after the engine has already begun playing it.
      if !canChangeSound, abs(audioDelay) > 0.2 { audioDelay = 0 }
    }
  }

  #if os(macOS)
    /// The device that ``selectAudioOutput(_:)`` chose. Nil for the one of the system.
    public var audioOutput: XVPMacAudioOutput? { audioWatch?.output }

    /// Play the sound on a device of ``XVPMacAudioOutput/choices()``. Nil follows the setting
    /// of the system. It stays when another source opens.
    ///
    /// If the device goes away, the player follows the system again, and pauses so that
    /// nobody else has to listen. It does so without ``handlesInterruptions`` as well.
    ///
    /// Throws ``XVPMacAudioOutput/Failure/unavailable`` if the device is not there, and then
    /// the last choice stays. A newer call takes the place of this one, which throws a
    /// `CancellationError`.
    public func selectAudioOutput(_ output: XVPMacAudioOutput?) async throws {
      try Task.checkCancellation()
      outputNumber += 1
      let number = outputNumber
      guard let output else { return try play(on: nil) }
      let watch = try await MacAudioWatch.start(output) { [weak self] in self?.outputLost($0) }
      try Task.checkCancellation()
      guard number == outputNumber else { throw CancellationError() }
      try play(on: watch)
    }
  #endif

  /// Play only this part, again and again. The player goes to its start when it is past the
  /// end, and leaves a paused player paused. Nil plays on. It ends with the source.
  ///
  /// Parts of less than a tenth of a second count as nil.
  public var repeatedSection: ClosedRange<TimeInterval>? {
    didSet {
      if let section = repeatedSection, !(section.upperBound - section.lowerBound >= 0.1) {
        repeatedSection = nil
      }
      if repeatedSection != nil { dropUpcoming() }
      stayInSection()
    }
  }

  // MARK: Breaks

  /// The ad or other item that plays now in a break of the stream. ``play()`` and
  /// ``pause()`` are for the break, while ``currentTime`` and ``timeline`` are still those
  /// of the stream. Needs ``PlaybackRoute/engine``.
  public var interstitial: Interstitial? { second?.interstitial }

  /// Leave the break and go on with the stream, if ``Interstitial/isSkippable`` says that a
  /// viewer may do that now.
  public func skipInterstitial() { (route as? EngineRoute)?.skipBreak() }

  /// The stretches that an HLS stream marks, such as programs and ads, in order. They come as
  /// playback gets close, and a live stream drops those that nobody can go back to. Needs
  /// ``PlaybackRoute/engine``.
  public var dateRanges: [DateRange] { (route as? EngineRoute)?.dateRanges ?? [] }

  // MARK: Tracks

  /// Qualities of the picture, the cheapest first.
  public var videoTracks: [MediaTrack] { tracks(of: .video) }
  /// Languages and qualities of the sound.
  public var audioTracks: [MediaTrack] { tracks(of: .audio) }
  /// Subtitles of the source, those in ``MediaSource/subtitles``, and those from
  /// ``addSubtitles(_:label:language:)``.
  public var subtitleTracks: [MediaTrack] {
    tracks(of: .subtitles) + externalSubtitles.map(\.track)
  }

  /// The quality that the viewer chose. Nil lets the player adapt to the network.
  public var selectedVideoTrack: MediaTrack? {
    get { track(chosen: .video) }
    set { route?.choose(newValue?.id, of: .video) }
  }

  /// The sound that the viewer hears. Set it to nil to follow the preferred language.
  public var selectedAudioTrack: MediaTrack? {
    get { track(chosen: .audio) ?? playingTrack(.audio) }
    set { route?.choose(newValue?.id, of: .audio) }
  }

  /// The subtitles that are shown. Nil turns them off.
  public var selectedSubtitleTrack: MediaTrack? {
    get { external?.track ?? track(chosen: .subtitles) }
    set {
      externalChoice = newValue.flatMap { $0.id.isExternal ? $0.id : nil }
      if newValue == nil || newValue?.id == secondaryChoice { secondarySubtitleTrack = nil }
      needsSubtitles = false
      route?.choose(externalChoice == nil ? newValue?.id : nil, of: .subtitles)
      loadExternalCues()
      showExternalCues()
      updateWindowText()
    }
  }

  /// The quality that the player loads now.
  public var currentVideoTrack: MediaTrack? { playingTrack(.video) }

  /// Show subtitles this many seconds later. A negative number shows them earlier.
  public var subtitleDelay: TimeInterval = 0 {
    didSet {
      for route in routes { route.setSubtitleDelay(subtitleDelay) }
      showExternalCues()
      updateWindowText()
    }
  }

  /// Subtitle tracks that can play alongside the primary track.
  public var availableSecondarySubtitles: [MediaTrack] {
    let selected = selectedSubtitleTrack?.id
    let film =
      (route as? EngineRoute)?.twoSubtitles
      ?? (activeRoute == .reader && classic?.software != nil && !isLive
        && opening?.source.mayBeDASH == false
        && opening?.source.url?.pathExtension.lowercased() != "m3u8")
    let embedded = tracks(of: .subtitles).filter {
      guard $0.id != selected else { return false }
      if activeRoute == .engine { return film || $0.isInsidePicture }
      guard film else { return false }
      return ["subrip", "mov_text", "webvtt", "text", "ass", "ssa"].contains($0.codec)
    }
    return embedded
      + externalSubtitles.compactMap { track in
        guard track.track.id != externalChoice else { return nil }
        if track.pictures != nil && activeRoute != .engine && classic?.software == nil {
          return nil
        }
        return track.track
      }
  }

  /// A second language, with its own time offset. PlayerView shows it above the primary subtitles.
  public var secondarySubtitleTrack: MediaTrack? {
    get { subtitleTracks.first { $0.id == secondaryChoice } }
    set {
      let choice = availableSecondarySubtitles.first { $0.id == newValue?.id }?.id
      guard choice != secondaryChoice else { return }
      let wasEmbedded = secondaryChoice?.isExternal == false
      secondaryChoice = choice
      if wasEmbedded || choice?.isExternal == false { selectSecondSubtitle() }
      loadExternalCues(second: true)
      showExternalCues()
      updateWindowText()
    }
  }

  /// Positive values show the second language later.
  public var secondarySubtitleDelay: TimeInterval = 0 {
    didSet {
      if secondaryChoice?.isExternal == false { selectSecondSubtitle() }
      showExternalCues()
      updateWindowText()
    }
  }

  /// The text in the second language at the current position.
  public private(set) var secondaryCues: [XVPCue] {
    get {
      guard secondaryChoice?.isExternal == false else { return secondExternalCues }
      return (route as? EngineRoute)?.secondCues ?? classic?.secondaryCues ?? []
    }
    set { secondExternalCues = newValue }
  }

  private func selectSecondSubtitle() {
    let index = secondaryChoice.flatMap { $0.isExternal ? nil : $0.index }
    (route as? EngineRoute)?.selectSecondSubtitle(index, delay: secondarySubtitleDelay)
    (route as? ClassicRoute)?.selectSecondSubtitle(index, delay: secondarySubtitleDelay)
  }

  private var secondExternalCues: [XVPCue] = []
  private var secondaryChoice: MediaTrack.ID?
  private var secondary: ExternalSubtitles? {
    guard let secondaryChoice else { return nil }
    return externalSubtitles.first { $0.track.id == secondaryChoice }
  }

  /// The full timeline of the selected external text track, for searching and replaying lines.
  public var searchableCues: [XVPCue] { externalChoice == nil ? [] : external?.cues ?? [] }

  /// The subtitles to show now. ``PlayerView`` draws them.
  public var cues: [SubtitleCue] {
    externalChoice == nil ? route?.cues ?? [] : externalCues
  }

  /// Add a Blu-ray picture file (.sup) or text such as SubRip or WebVTT.
  /// They stay until the player closes.
  @discardableResult
  public func addSubtitles(
    _ data: Data, label: String, language: String = ""
  ) async throws(PlaybackError) -> MediaTrack {
    let session = isReady
    let document = try await SubtitleDocument.read(data, duration: duration)
    // Another source may have opened in the meantime.
    guard session === isReady else { throw .cancelled }
    var track = MediaTrack(id: .external(externalSubtitles.count))
    track.label = label
    track.language = language
    let subtitles = ExternalSubtitles(track: track, document: document)
    externalSubtitles.append(subtitles)
    return subtitles.track
  }

  // MARK: The system

  /// What the lock screen, the Control Center and remote controls show. Setting it also
  /// makes them control this player, and so does playing. Nil leaves them alone.
  public var nowPlaying: NowPlaying? {
    didSet {
      claimsControls = nowPlaying != nil
      updateControls()
    }
  }

  /// How many seconds the skip buttons go back and forward, those of the system and those of
  /// ``PlayerControls``.
  public var skipInterval: TimeInterval = 10 {
    didSet { if skipInterval != oldValue { updateControls() } }
  }

  /// Pause for a call or when the headphones are gone, and go on after a call. An
  /// application that turns this off has to do it.
  public var handlesInterruptions = true

  // MARK: Looking closer

  /// The picture on the screen in its full size. Subtitles are in it only if the route draws
  /// them into the picture, as ``PlaybackRoute/reader`` does.
  public func snapshot() async -> CGImage? {
    if let overlay { return await overlay.snapshot() }
    guard let route else { return nil }
    let seek = seekNumber
    let time = currentTime
    if let picture = await route.snapshot() { return picture }
    // A covered window can lose its displayed buffer after a seek. Decode the
    // requested frame separately only when the file has one unambiguous picture.
    guard route === self.route, seek == seekNumber, !isLive,
      videoTracks.count == 1, selectedSubtitleTrack == nil,
      let source = opening?.source, case .url(let file) = source.origin,
      file.isFileURL, source.kind != .stream, source.backups.isEmpty,
      route.kind == .engine || (route.kind == .reader && classic?.snapshotFile == file)
    else { return nil }
    let picture = try? await XVPMedia.thumbnail(
      file, at: time, maximumSize: 4096, options: classic?.options ?? .init())
    guard route === self.route, seek == seekNumber, !Task.isCancelled else { return nil }
    return picture
  }

  /// What playing took so far.
  public func statistics() async -> PlaybackStatistics {
    guard var statistics = await route?.statistics() else { return PlaybackStatistics() }
    statistics.startDelay = viewing.startDelay
    statistics.played = viewing.played()
    statistics.reconnects = viewing.reconnects
    return statistics
  }

  // MARK: Previews

  /// The position to show a small picture of, such as the one under a finger. Nil ends it.
  public var previewTime: TimeInterval? {
    didSet {
      guard previewTime != oldValue else { return }
      if previewTime == nil { previewImage = nil }
      route?.preview(at: previewTime)
    }
  }

  /// A small picture near ``previewTime``, once there is one. The last one stays until the
  /// next is ready.
  public private(set) var previewImage: CGImage?

  // MARK: The small window

  /// Shows this player above other applications.
  public let pictureInPicture = PictureInPicture()

  // MARK: Inside

  private(set) var route: (any Route)?
  private var failure: PlaybackError?
  @ObservationIgnored private var stage: Stage?
  @ObservationIgnored private var opening: Opening?
  @ObservationIgnored private var isReady = Gate()
  @ObservationIgnored private var ticker: Task<Void, Never>?
  /// Whether it played to its end, and nobody has paused since.
  @ObservationIgnored private var hasWatched = false
  /// How often somebody went to another position.
  @ObservationIgnored private(set) var seekNumber = 0
  @ObservationIgnored private(set) lazy var systemControls = SystemControls(player: self)
  @ObservationIgnored private var systemEvents: SystemEvents?
  @ObservationIgnored private let keepsPicture: Bool
  @ObservationIgnored private var isInterrupted = false
  /// Whether the source has begun, so that there is something to show or to hear.
  @ObservationIgnored private var hasStarted = false
  /// The next word to the system takes its controls away from another player.
  @ObservationIgnored private var claimsControls = false
  /// How often the system hears of a change, and the change that still waits.
  private static let systemPause = Duration.milliseconds(200)
  @ObservationIgnored private var lastSystemUpdate = ContinuousClock.now - systemPause
  @ObservationIgnored private var systemUpdate: Task<Void, Never>?
  @ObservationIgnored private var toldPlaying = false
  /// When the system paused AVPlayer without asking.
  @ObservationIgnored private var pausedBySystem: ContinuousClock.Instant?
  /// What the listeners heard last.
  @ObservationIgnored private var announced = PlaybackStatus.idle
  @ObservationIgnored private var announcedTracks: [MediaTrack.Kind: MediaTrack] = [:]
  @ObservationIgnored private var announcedItem: Interstitial?
  /// Up to where they know which stretches of the stream began.
  @ObservationIgnored private var heardUntil: TimeInterval?
  @ObservationIgnored private var viewing = Viewing()
  /// Routes that are closed and may still read their source.
  @ObservationIgnored private var leaving: [ObjectIdentifier: Task<Void, Never>] = [:]
  private var externalSubtitles: [ExternalSubtitles] = []
  private var externalChoice: MediaTrack.ID?
  private var externalCues: [XVPCue] = []
  @ObservationIgnored private var externalLoad: Task<Void, Never>?
  @ObservationIgnored private var secondaryLoad: Task<Void, Never>?
  @ObservationIgnored private let hub = Broadcast<PlaybackEvent>()

  @ObservationIgnored private var routeNumber = UUID()
  @ObservationIgnored private var needsSubtitles = true
  /// The sound and the subtitles of the last route, each with all that it had, until the next
  /// one has them.
  @ObservationIgnored private var keptTracks: [(track: MediaTrack, all: [MediaTrack])] = []
  /// Gets the reader ready, while the route goes on.
  @ObservationIgnored private(set) var handover: Handover?
  /// The receiver that has the sound over AirPlay, and the one whose picture was tried.
  @ObservationIgnored private var airPlay: String?
  @ObservationIgnored private var triedAirPlay: String?
  /// The picture may be on its way back from a television.
  @ObservationIgnored private var homecoming: Task<Void, Never>?
  /// The item that follows without a gap.
  @ObservationIgnored private var upcoming: Upcoming?
  /// The one that gets ready after that is gone.
  @ObservationIgnored private var waiting: (item: PlaybackQueue.Item, repeats: Bool)?
  /// What plays, and what gets ready to go on for it.
  private var routes: [any Route] {
    [route, handover?.route, upcoming?.route].compactMap(\.self)
  }
  /// For a queue: it is time to prepare the next item, and that item plays now.
  @ObservationIgnored var onEnding: (() -> Void)?
  @ObservationIgnored var onFollowing: ((PlaybackQueue.Item) -> Void)?
  #if os(macOS)
    /// Knows when the device goes away that the application chose.
    private(set) var audioWatch: MacAudioWatch?
    @ObservationIgnored private var outputNumber = 0
  #endif
  /// Steps to another picture that are on their way.
  @ObservationIgnored private var steps = 0
  /// The engine left its last picture on the screen.
  @ObservationIgnored private var leftPicture = false

  /// A source on its way, with the routes that were not tried yet.
  private struct Opening {
    let source: MediaSource
    var options: PlaybackOptions
    var routes: [PlaybackRoute]
    /// Whether the reader comes first, to change the sound.
    var beginsWithSound = false
    /// A route plays only to change the sound or for a television, and one of the others could
    /// go on.
    var standsIn = false
  }

  /// An item that gets ready on the outputs of the one that plays.
  private struct Upcoming {
    let item: PlaybackQueue.Item
    /// The same item plays now.
    let repeats: Bool
    let number: UUID
    let opening: Opening
    let route: EngineRoute
    /// Whether nobody chose its first subtitles yet.
    var needsSubtitles = true
    /// Nobody wants it any more. The pipeline says whether it plays all the same.
    var isDropped = false
  }

  /// The system needs a moment to look for its decoders and at the display. Whoever makes a
  /// player before there is something to open does not wait for that.
  private static let warmUp: Void = {
    xvp_apple_v1_prepare()
    DispatchQueue.global(qos: .userInitiated).async { _ = HighDynamicRange.isShown }
  }()

  public init() {
    Self.warmUp
    keepsPicture = false
    pictureInPicture.player = self
    systemEvents = SystemEvents { [weak self] event in self?.handle(event) }
    followTracks()
    followTelevision()
  }

  /// A player for the breaks in another one, which tells it what the system wants. The
  /// last picture of an ad stays until the next one is there.
  init(for _: SecondPlayer) { keepsPicture = true }

  isolated deinit {
    pictureInPicture.attach(nil)
    ticker?.cancel()
    homecoming?.cancel()
    handover?.cancel()
    handover?.route.close()
    route?.close()
    upcoming?.route.close()
    isReady.open(.failure(.cancelled))
  }

  // MARK: Opening

  /// Open an address: a stream or a file, on a server or on this device.
  ///
  /// Returns once the player can start. Everything that was open before is closed.
  public func open(
    _ url: URL, options: PlaybackOptions = .init(), autoplay: Bool = false
  ) async throws(PlaybackError) {
    try await open(MediaSource(url), options: options, autoplay: autoplay)
  }

  /// Open a source.
  ///
  /// Returns once the player can start. Everything that was open before is closed. If the
  /// task is cancelled, the player closes again.
  public func open(
    _ source: MediaSource, options: PlaybackOptions = .init(), autoplay: Bool = false
  ) async throws(PlaybackError) {
    let stored = source.now
    // A route that the app chose may only play from the network.
    let source = Self.routes(stored, options).isEmpty ? source : stored
    close(keepsPicture: keepsPicture)
    isPlaying = autoplay
    clock.time = options.start ?? 0
    canChangeSound = Self.mayChangeSound(source, options)
    let limit = canChangeSound ? options.processing.audioDelayLimit(for: source.url) : 0.2
    if abs(audioDelay) > limit { audioDelay = 0 }
    externalSubtitles = ExternalSubtitles.all(of: source)
    if options.playsVideoOverAirPlay { airPlay = SystemEvents.airPlay }
    let opening = opening(source, options)
    self.opening = opening
    if opening.routes.isEmpty {
      fail(PlaybackError(.unsupported, "No route plays this source with these options."))
    }
    startNextRoute()
    // Nothing opens the gate again for a source that failed at once.
    if let failure { throw failure }
    try await waitUntilReady()
  }

  private func opening(_ source: MediaSource, _ options: PlaybackOptions) -> Opening {
    let routes = Self.routes(source, options)
    // Options that need the reader leave nothing that could play without it.
    let needsReader = options.processing.requiresReader
    // The reader cannot tell which sound of DASH describes the picture, so the engine finds it.
    let needsEngine =
      options.describesPicture == true && source.mayBeDASH
      || (source.mayUseEngineEqualizer && abs(audioDelay) <= 0.2)
    return Opening(
      source: source, options: options, routes: routes,
      beginsWithSound: needsSoundReader && Self.mayChangeSound(source, options) && !routes.isEmpty
        && !needsReader && !needsEngine)
  }

  /// If the task is cancelled in the meantime, the player closes.
  private func waitUntilReady() async throws(PlaybackError) {
    let ready = isReady
    do {
      try await ready.wait()
    } catch {
      if Task.isCancelled, ready === isReady { close() }
      throw error
    }
  }

  /// Close, and come back once nothing reads the source any more. After that, an
  /// application can move a file, or give back the permission to read it.
  public func shutdown() async {
    close()
    for route in leaving.values { await route.value }
  }

  /// Stop, and give everything back that the source took. The player can open another.
  public func close() { close(keepsPicture: false) }

  private func close(keepsPicture: Bool) {
    opening = nil
    leaveRoute(keepsPicture: keepsPicture)
    route = nil
    forgetSource()
    canChangeSound = true
    announced = .idle
    isInterrupted = false
    isPlaying = false
    stopTicking()
    // The next source keeps what this one had.
    if systemControls.isOwner { claimsControls = true }
    systemControls.release()
  }

  /// What the player knows of a source goes with it.
  private func forgetSource(repeats: Bool = false) {
    isReady.open(.failure(.cancelled))
    isReady = Gate()
    keptTracks = []
    failure = nil
    hasStarted = false
    hasWatched = false
    pausedBySystem = nil
    routeFailure = nil
    previewTime = nil
    repeatedSection = nil
    setSeekTarget(nil)
    clock.time = 0
    announcedItem = nil
    heardUntil = nil
    guard !repeats else { return }
    triedAirPlay = nil
    announcedTracks = [:]
    viewing = Viewing()
    needsSubtitles = true
    externalLoad?.cancel()
    secondaryLoad?.cancel()
    externalSubtitles = []
    externalChoice = nil
    externalCues = []
    secondaryChoice = nil
    secondarySubtitleDelay = 0
  }

  private func leaveRoute(keepsPicture: Bool = false) {
    endHandover()
    // Nobody hears any more that the break of this source is over.
    if overlay != nil { pictureInPicture.follow(surface) }
    if let route { leave(route, keepsPicture: keepsPicture) }
    endUpcoming()
  }

  private func leave(_ route: any Route, keepsPicture: Bool = false) {
    if let engine = route as? EngineRoute {
      engine.close(keepsPicture: keepsPicture)
    } else {
      route.close()
    }
    let id = ObjectIdentifier(route)
    leaving[id] = Task { [weak self] in
      await route.finished()
      self?.leaving[id] = nil
    }
  }

  /// The routes that may play a source, the best first. None can if the source, the changes
  /// and the choice of the application contradict each other.
  static func routes(_ source: MediaSource, _ options: PlaybackOptions) -> [PlaybackRoute] {
    var only = options.route.map { [$0] }
    if options.processing.requiresReader { only = only?.filter { $0 == .reader } ?? [.reader] }
    if case .stored = source.origin { only = only?.filter { $0 == .engine } ?? [.engine] }
    if case .asset = source.origin { only = only?.filter { $0 == .system } ?? [.system] }
    if let only { return only }
    switch source.url?.scheme?.lowercased() {
    case nil: return [.engine, .reader]
    case "http", "https", "file":
      let isStream = source.kind == .stream || source.url?.pathExtension.lowercased() == "m3u8"
      let routes: [PlaybackRoute] =
        if isStream {
          [.engine, .system, .reader]
        } else if source.isBroadcast {
          // The engine would connect only to find out that it cannot play this.
          [.reader, .engine, .system]
        } else {
          [.engine, .reader, .system]
        }
      // AVPlayer sends requests of its own, without these.
      return source.changesRequests ? routes.filter { $0 != .system } : routes
    default: return [.reader]
    }
  }

  private func startNextRoute() {
    guard var opening, opening.beginsWithSound || !opening.routes.isEmpty else { return }
    let kind = opening.beginsWithSound ? .reader : opening.routes.removeFirst()
    opening.standsIn = opening.beginsWithSound
    opening.beginsWithSound = false
    self.opening = opening
    leaveRoute()
    hasStarted = false
    let number = UUID()
    routeNumber = number
    let route = makeRoute(
      kind, opening.source, opening.options, number: number, playing: isPlaying)
    self.route = route
    passSettings(to: route)
    updatePicture()
  }

  private func makeRoute(
    _ kind: PlaybackRoute, _ source: MediaSource, _ options: PlaybackOptions, number: UUID,
    playing: Bool, follows: Bool = false
  ) -> any Route {
    // A route that is gone can still have a word on its way.
    let report: (RouteChange) -> Void = { [weak self] change in
      guard let self else { return }
      if number == routeNumber {
        receive(change)
      } else if number == handover?.number {
        handover?.receive(change)
      } else if let upcoming, number == upcoming.number {
        receive(change, of: upcoming)
      }
    }
    if kind == .engine {
      let stage = stage ?? Stage()
      self.stage = stage
      var preferences = options.core
      preferences.surface = surfaceSize
      let core = CoreSource(source, options)
      let second = core.playsBreaks ? SecondPlayer(source, options, session: core.session) : nil
      if leftPicture { stage.pipeline.perform { $0.clear() } }
      leftPicture = false
      let route = EngineRoute(
        core, loader: Loader(source), preferences: preferences, stage: stage,
        playing: playing, follows: follows, second: second, report: report)
      second?.setSurfaceSize(surfaceSize)
      return route
    }
    var options = options
    if kind == .reader, canChangeSound {
      options.processing.equalizer = sound.equalizer
      options.processing.audioDelay = sound.delay
    }
    return ClassicRoute(source, kind: kind, options: options, playing: playing, report: report)
  }

  /// A reader that gets ready stays silent.
  private func passVolume() {
    route?.setVolume(volume, isMuted: isMuted)
    upcoming?.route.setVolume(volume, isMuted: isMuted)
  }

  /// What stays when another source or another route comes.
  private func passSettings(to route: any Route) {
    route.setVolume(volume, isMuted: isMuted)
    if rate != 1 { route.setRate(rate) }
    if subtitleDelay != 0 { route.setSubtitleDelay(subtitleDelay) }
    if let equalizer, opening?.source.mayUseEngineEqualizer == true {
      (route as? EngineRoute)?.setEqualizer(equalizer)
    }
    if audioDelay != 0 && abs(audioDelay) <= 0.2 {
      (route as? EngineRoute)?.setAudioDelay(audioDelay)
    }
    #if os(macOS)
      // A device that was just chosen is there, and the default needs nothing.
      try? route.setAudioOutput(audioWatch)
    #endif
  }

  #if os(macOS)
    /// Use a device that somebody watches. Nil is the default of the system.
    func play(on watch: MacAudioWatch?) throws {
      try route?.setAudioOutput(watch)
      try handover?.route.setAudioOutput(watch)
      try upcoming?.route.setAudioOutput(watch)
      audioWatch = watch
    }

    func outputLost(_ watch: MacAudioWatch) {
      guard watch === audioWatch else { return }
      if isPlaying { pause() }
      // Without a default device the choice stays, for the application to choose again.
      try? play(on: nil)
    }
  #endif

  func receive(_ change: RouteChange) {
    switch change {
    case .declined(let error) where canGoOn(after: error),
      .status(.failed(let error)) where canGoOn(after: error):
      // The source comes first, and the changes of its sound after that.
      if route?.kind == .reader { canChangeSound = false }
      keepPlace()
      startNextRoute()
    case .declined(let error):
      if route?.kind == .reader { canChangeSound = false }
      routeFailure = routeFailure ?? error
      guard opening?.routes.isEmpty == false else { return fail(routeFailure ?? error) }
      keepPlace()
      startNextRoute()
    case .status(let status):
      switch status {
      case .failed(let error): return fail(error)
      case .idle, .loading: break
      // Another server may still have the source.
      case .reconnecting where !hasStarted: break
      case .ended:
        hasStarted = true
        isReady.open()
        // The end of the source can come before the end of the section.
        if let section = repeatedSection, isPlaying {
          return seek(to: section.lowerBound)
        }
        (hasWatched, isPlaying) = (isPlaying, false)
      case .paused, .playing, .buffering, .reconnecting:
        hasStarted = true
        followSystem()
        chooseKeptTracks()
        chooseFirstSubtitles()
        if pictureInPicture.isActive, !hasWindowText { updateWindowText() }
        changeSound()
        goToTelevision()
        announceTracks()
        isReady.open()
      }
      if status == .playing { startTicking() } else { stopTicking() }
      announce(status)
    case .preview(let image):
      if previewTime != nil { previewImage = image }
      // The system shows nothing of it.
      return
    case .interstitial:
      announceBreak()
      pictureInPicture.follow(overlay?.surface ?? surface)
      updatePicture()
      showPosition()
    case .metadata(let metadata):
      tell(.metadata(metadata))
      return
    case .ending:
      // Somebody who goes back may never need the next item.
      if isEnding { onEnding?() } else { dropUpcoming() }
      return
    // Only a route that was not on yet says this.
    case .tookOver, .dropped: return
    }
    updateSystem()
  }

  private func announce(_ status: PlaybackStatus) {
    guard status != announced else { return }
    announced = status
    viewing.hear(status)
    tell(.statusChanged(status))
  }

  /// For the queue as well.
  func tell(_ event: PlaybackEvent) { hub.send(event) }

  private func announceBreak() {
    let (last, item) = (announcedItem, interstitial)
    announcedItem = item
    guard item?.id != last?.id || item?.index != last?.index else { return }
    if let last { tell(.interstitialEnded(last, endsBreak: item?.id != last.id)) }
    if let item { tell(.interstitialStarted(item)) }
  }

  /// Each route learns in a way of its own what plays, so this watches the result.
  private func followTracks() {
    withObservationTracking {
      announceTracks()
    } onChange: { [weak self] in
      // This comes before the change.
      Task { @MainActor in self?.followTracks() }
    }
  }

  private func announceTracks() {
    let tracks = [
      (MediaTrack.Kind.video, currentVideoTrack), (.audio, playingTrack(.audio)),
      (.subtitles, selectedSubtitleTrack),
    ]
    // A route on its way does not know them yet.
    guard hasStarted else { return }
    for (kind, track) in tracks where announcedTracks[kind] != track {
      announcedTracks[kind] = track
      tell(.trackChanged(track, of: kind))
    }
  }

  /// Tell which stretches begin between the last position and this one.
  private func announceDateRanges(until position: TimeInterval) {
    let last = heardUntil ?? position - 0.25
    heardUntil = position
    for range in dateRanges where last < range.start && range.start <= position {
      tell(.dateRangeStarted(range))
    }
  }

  /// The small window of the system and a television drive AVPlayer themselves.
  private func followSystem() {
    guard route?.kind == .system, let wants = classic?.wantsPlayback, wants != isPlaying else {
      return
    }
    pausedBySystem = wants ? nil : .now
    isPlaying = wants
  }

  /// Whether the source can go on without the changes of its sound.
  private func canGoOn(after error: PlaybackError) -> Bool {
    guard let opening, opening.standsIn else { return false }
    // The reader alone would find the same server and the same network again.
    return opening.routes != [.reader] || error.mayPlayElsewhere
  }

  /// Let the next route go on where this one stops, with the same tracks. One that never
  /// began leaves everything as the application wanted it.
  private func keepPlace() {
    guard hasStarted else { return }
    // The route before the reader counts a live stream in the same way. Others may not.
    let countsAlike = opening?.standsIn == true && route?.kind == .reader
    if !isLive || countsAlike { opening?.options.start = currentTime }
    keptTracks = []
    if let track = selectedAudioTrack {
      opening?.options.audioLanguage = track.language
      keptTracks.append((track, audioTracks))
    }
    if !needsSubtitles, externalChoice == nil {
      let track = track(chosen: .subtitles)
      opening?.options.subtitleLanguages = track.map { [$0.language] } ?? []
      needsSubtitles = true
      if let track { keptTracks.append((track, tracks(of: .subtitles))) }
    }
  }

  /// Several tracks can be in one language, so that alone does not always tell.
  private func chooseKeptTracks() {
    guard let route else { return }
    for (track, all) in keptTracks {
      let kind = track.kind
      guard let same = tracks(of: kind).counterpart(of: track, among: all) else { continue }
      if kind == .subtitles { needsSubtitles = false }
      let current = kind == .audio ? route.playing[kind] : route.chosen[kind]
      if same.id != current { route.choose(same.id, of: kind) }
    }
    keptTracks = []
  }

  /// Show the subtitles that the viewer wants, unless somebody already chose.
  private func chooseFirstSubtitles() {
    guard needsSubtitles, let route, let options = opening?.options else { return }
    needsSubtitles = false
    let track = options.firstSubtitles(on: route.kind)?
      .pick(from: subtitleTracks, sound: selectedAudioTrack?.language ?? "")
    guard let track else { return }
    if track.id.isExternal {
      externalChoice = track.id
      loadExternalCues()
    } else {
      route.choose(track.id, of: .subtitles)
    }
  }

  // MARK: What follows

  /// Whether the source is over soon, so that another one can get ready.
  var isEnding: Bool { (route as? EngineRoute)?.isEnding == true && failure == nil }

  /// Get an item ready that follows this one without a gap. Nil if none does.
  ///
  /// Only the engine can do it. Any other item opens once this one is over.
  func prepare(_ item: PlaybackQueue.Item?, repeats: Bool) {
    if let item, let upcoming, !upcoming.isDropped, upcoming.item.version == item.version,
      upcoming.repeats == repeats
    {
      return
    }
    dropUpcoming()
    guard upcoming == nil else {
      waiting = item.map { ($0, repeats) }
      return
    }
    guard let item, route is EngineRoute, handover == nil, repeatedSection == nil else { return }
    // A download can have fewer tracks, and whoever hears an item again keeps theirs.
    let source = repeats ? item.source : item.source.now
    var opening = opening(source, item.options)
    // Whoever hears an item again begins at its start.
    if repeats { opening.options.start = nil }
    guard opening.routes.first == .engine, !opening.beginsWithSound else { return }
    opening.routes.removeFirst()
    let number = UUID()
    let next = makeRoute(
      .engine, source, opening.options, number: number, playing: false, follows: true)
    guard let next = next as? EngineRoute else { return }
    passSettings(to: next)
    upcoming = Upcoming(
      item: item, repeats: repeats, number: number, opening: opening, route: next)
  }

  /// Let go of the next item. It can play already while the word about that is on its way, so
  /// this waits for what the pipeline says.
  private func dropUpcoming() {
    waiting = nil
    guard let upcoming, !upcoming.isDropped else { return }
    self.upcoming?.isDropped = true
    upcoming.route.drop()
  }

  /// Close the next item, whether it plays or not.
  private func endUpcoming() {
    waiting = nil
    guard let upcoming else { return }
    self.upcoming = nil
    leave(upcoming.route)
  }

  private func receive(_ change: RouteChange, of upcoming: Upcoming) {
    switch change {
    // A show would go on without the viewer, so it opens again at its turn.
    case .status(.paused) where upcoming.route.isLive: dropUpcoming()
    // The words have to be there with the first picture.
    case .status(.paused): chooseTracks(of: upcoming)
    // It opens again at its turn, and then the viewer sees what is wrong.
    case .declined, .status(.failed): dropUpcoming()
    case .tookOver:
      replaceRoute(with: upcoming)
      let next = upcoming.route
      // Nobody waited for it, and no news says that it plays.
      if !upcoming.repeats {
        viewing.wish()
        viewing.hear(announced)
      }
      receive(.status(next.status))
      // The last word can have come too late for the pipeline.
      isPlaying ? next.play() : next.pause()
      showPosition()
      onFollowing?(upcoming.item)
    case .dropped:
      let waiting = waiting
      endUpcoming()
      if let waiting { prepare(waiting.item, repeats: waiting.repeats) }
    case .status, .preview, .interstitial, .metadata, .ending: break
    }
  }

  /// Choose what the viewer wants, or what they chose the last time.
  private func chooseTracks(of upcoming: Upcoming) {
    let (next, opening) = (upcoming.route, upcoming.opening)
    guard upcoming.repeats, let route else {
      let subtitles = next.tracks.filter { $0.kind == .subtitles }
      let sound = next.tracks.first { $0.id == next.playing[.audio] }
      let files = ExternalSubtitles.all(of: opening.source).map(\.track)
      let track = opening.options.firstSubtitles(on: .engine)?
        .pick(from: subtitles + files, sound: sound?.language ?? "")
      // A file belongs to the item that is open.
      if let track, track.id.isExternal { return }
      self.upcoming?.needsSubtitles = false
      if let track { next.choose(track.id, of: .subtitles) }
      return
    }
    for kind in [MediaTrack.Kind.video, .audio, .subtitles]
    where next.chosen[kind] != route.chosen[kind] {
      next.choose(route.chosen[kind], of: kind)
    }
  }

  /// Play an item that is ready, whatever plays now. False if this is another one.
  func skip(to item: PlaybackQueue.Item) async throws(PlaybackError) -> Bool {
    guard let upcoming, !upcoming.isDropped, upcoming.item.version == item.version,
      !upcoming.repeats
    else { return false }
    isInterrupted = false
    isPlaying = true
    replaceRoute(with: upcoming)
    viewing.wish()
    clock.time = item.options.start ?? 0
    announced = .idle
    stopTicking()
    upcoming.route.skipToThis()
    updateSystem()
    try await waitUntilReady()
    return true
  }

  private func replaceRoute(with next: Upcoming) {
    if next.repeats { chooseTracks(of: next) }
    upcoming = nil
    leaveRoute(keepsPicture: true)
    route = next.route
    routeNumber = next.number
    opening = next.opening
    forgetSource(repeats: next.repeats)
    if !next.repeats { externalSubtitles = ExternalSubtitles.all(of: next.opening.source) }
    // They were chosen before it began.
    needsSubtitles = needsSubtitles && next.needsSubtitles
    canChangeSound = Self.mayChangeSound(next.opening.source, next.opening.options)
    updatePicture()
  }

  // MARK: The sound

  /// How the reader should change the sound of the source that is open.
  var sound: SoundChange {
    let own = opening?.options.processing
    return SoundChange(
      equalizer: equalizer ?? own?.equalizer,
      delay: audioDelay != 0 ? audioDelay : own?.audioDelay ?? 0)
  }

  /// Whether the reader could change the sound of a source, as far as one can say before it
  /// tries.
  static func mayChangeSound(_ source: MediaSource, _ options: PlaybackOptions) -> Bool {
    guard options.route ?? .reader == .reader else { return false }
    return switch source.origin {
    case .asset, .stored: false
    case .bytes: true
    // The reader sends requests of its own.
    case .url(let url):
      source.prepareRequest == nil && url.pathExtension.lowercased() != "m3u8"
    }
  }

  private func delaySound() {
    if abs(audioDelay) <= 0.2 {
      (route as? EngineRoute)?.setAudioDelay(audioDelay)
      upcoming?.route.setAudioDelay(audioDelay)
    }
    changeSound()
  }

  private var engineChangesSound: Bool {
    guard opening?.source.mayUseEngineEqualizer == true else { return false }
    let track = playingTrack(.audio) ?? audioTracks.first
    if let channels = track?.channels, channels > 2 { return false }
    // A separate HLS rendition often names the codec only in the variant.
    let codec = track?.codec ?? ""
    let mime = codec.isEmpty ? currentVideoTrack?.codec ?? videoTracks.first?.codec ?? "" : codec
    return mime.split(whereSeparator: { ", \"".contains($0) }).contains("mp4a.40.2")
  }

  private func changeSound() {
    if let engine = route as? EngineRoute, hasStarted, engineChangesSound, abs(audioDelay) <= 0.2 {
      canChangeSound = true
      if handover?.route.kind == .reader { endHandover() }
      engine.setEqualizer(equalizer)
      return
    }
    // The next item begins with the reader as well.
    if needsSoundReader { dropUpcoming() }
    // The picture on a television is worth more than an equalizer.
    guard let opening, hasStarted, canChangeSound, !isPlayingExternally else { return }
    if let reader = route as? ClassicRoute, reader.kind == .reader {
      guard reader.changesSound else {
        canChangeSound = false
        return
      }
      return reader.setSound(sound)
    }
    guard needsSoundReader else {
      if handover?.route.kind == .reader { endHandover() }
      return
    }
    // After the end, or without a connection, this waits until it plays on.
    let isSteady = [.paused, .playing, .buffering].contains(status)
    guard handover == nil, isSteady, failure == nil else { return }
    prepare(.reader, for: opening)
  }

  /// Let AVPlayer get ready to go on if the sound goes over AirPlay. Only its picture can go
  /// there as well, and only it knows whether that is a television or a speaker.
  private func goToTelevision() {
    guard let opening, mayGoToTelevision, let airPlay, airPlay != triedAirPlay,
      route is EngineRoute, status == .playing, !videoTracks.isEmpty, second?.interstitial == nil,
      handover == nil, !needsSoundReader, failure == nil
    else { return }
    triedAirPlay = airPlay
    prepare(.system, for: opening)
  }

  /// Whether the picture can go to a television while another route than AVPlayer plays.
  var mayGoToTelevision: Bool {
    guard let opening, opening.options.playsVideoOverAirPlay else { return false }
    return Self.routes(opening.source, opening.options).contains(.system)
  }

  /// See whether the television gave the picture back.
  private func followTelevision() {
    let isExternal = withObservationTracking {
      isPlayingExternally
    } onChange: { [weak self] in
      Task { @MainActor in self?.followTelevision() }
    }
    homecoming?.cancel()
    guard !isExternal, opening?.standsIn == true, route?.kind == .system else { return }
    // AVPlayer can say so for a moment, and mean nothing by it.
    homecoming = Task { [weak self, routeNumber] in
      guard (try? await Task.sleep(for: .seconds(1))) != nil, let self else { return }
      // Another source can be open by now.
      guard route != nil, routeNumber == self.routeNumber else { return }
      keepPlace()
      startNextRoute()
    }
  }

  /// Get a route ready to go on for the one that plays.
  private func prepare(_ kind: PlaybackRoute, for opening: Opening) {
    let number = UUID()
    let start = currentTime
    var options = opening.options
    options.start = kind == .reader || !isLive ? start : nil
    if let language = selectedAudioTrack?.language { options.audioLanguage = language }
    let next = makeRoute(kind, opening.source, options, number: number, playing: false)
    guard let next = next as? ClassicRoute else { return }
    passSettings(to: next)
    // Two of them would be heard.
    next.setVolume(volume, isMuted: true)
    handover = Handover(next, number: number, start: start, for: self)
  }

  private func endHandover() {
    guard let handover else { return }
    self.handover = nil
    handover.cancel()
    leave(handover.route)
  }

  /// The other route cannot play this, or not from here. The one that plays goes on.
  func giveUp(_ handover: Handover) {
    guard handover === self.handover else { return }
    if handover.route.kind == .reader { canChangeSound = false }
    endHandover()
    // An equalizer waits while AVPlayer asks for a television.
    if handover.route.kind == .system { changeSound() }
  }

  /// The other route is where this one is, and goes on for it.
  func finish(_ handover: Handover) {
    guard handover === self.handover, let last = route else { return }
    let next = handover.route
    // There is nothing to go on with. The next beginning gets a reader of its own.
    guard status != .ended, next.status != .ended else { return endHandover() }
    let place = currentTime
    endUpcoming()
    self.handover = nil
    opening?.routes.insert(last.kind, at: 0)
    opening?.standsIn = true
    next.keepCover(of: last.info)
    // A view needs a moment to show the next picture.
    leftPicture = last is EngineRoute
    leave(last, keepsPicture: true)
    routeNumber = handover.number
    route = next
    next.setVolume(volume, isMuted: isMuted)
    if let previewTime { next.preview(at: previewTime) }
    next.setPlaying(isPlaying)
    pictureInPicture.follow(surface)
    receive(.status(next.status))
    // While it plays nobody sees a small distance. A picture that stands still has to be the
    // one that the viewer went to, and somebody who looks for a place can be ahead of this.
    let isEarlier = !isPlaying && abs(handover.target - place) > 0.001
    let isElsewhere = isEarlier || abs(next.position - place) > 0.25
    if handover.keepsPlace, isElsewhere { seek(to: place) }
  }

  /// Tell the system what changed. It counts the seconds by itself.
  private func updateSystem() {
    pictureInPicture.update()
    guard nowPlaying != nil else { return }
    // Other processes hear of this. A hand on the timeline would tell them many times a second,
    // but whoever plays or stops wants to see that at once.
    let pause = Self.systemPause - (.now - lastSystemUpdate)
    guard pause > .zero, !claimsControls, toldPlaying == isPlaying else {
      return updateControls()
    }
    guard systemUpdate == nil else { return }
    systemUpdate = Task { [weak self] in
      guard (try? await Task.sleep(for: pause)) != nil else { return }
      self?.updateControls()
    }
  }

  private func updateControls() {
    systemUpdate?.cancel()
    systemUpdate = nil
    (lastSystemUpdate, toldPlaying) = (.now, isPlaying)
    guard let nowPlaying else { return systemControls.release() }
    systemControls.publish(nowPlaying, takes: claimsControls)
    if status != .idle { claimsControls = false }
  }

  /// On a device of its own, a player does not notice what happens to the system's.
  private var followsSystemOutput: Bool {
    #if os(macOS)
      audioOutput == nil
    #else
      true
    #endif
  }

  func handle(_ event: SystemEvent) {
    switch event {
    case .interrupted where handlesInterruptions && (isPlaying || wasJustPausedBySystem):
      pause()
      isInterrupted = true
    case .interruptionEnded(let mayResume):
      if isInterrupted, mayResume { play() }
      isInterrupted = false
    case .outputLost where handlesInterruptions && isPlaying && followsSystemOutput: pause()
    case .outputChanged(let airPlay):
      self.airPlay = airPlay
      if airPlay != triedAirPlay { triedAirPlay = nil }
      goToTelevision()
    case .outputReset:
      (route as? EngineRoute)?.restore()
      classic?.resetSampleOutput()
      second?.handle(event)
    case .enteredBackground, .leftBackground:
      isInBackground = event == .enteredBackground
      updatePicture()
    case .displayChanged(let showsHighDynamicRange):
      prefer { $0.showsHighDynamicRange = showsHighDynamicRange }
      second?.handle(event)
    case .memoryChanged(let isScarce):
      (route as? EngineRoute)?.saveMemory(isScarce)
      upcoming?.route.saveMemory(isScarce)
      second?.handle(event)
    case .interrupted, .outputLost: break
    }
  }

  /// AVPlayer can stop for a call before the notification about it is here.
  private var wasJustPausedBySystem: Bool {
    pausedBySystem.map { .now - $0 < .seconds(1) } ?? false
  }

  private func fail(_ error: PlaybackError) {
    guard failure == nil else { return }
    endHandover()
    failure = error
    isPlaying = false
    stopTicking()
    isReady.open(.failure(error))
    announce(.failed(error))
    updateSystem()
  }

  // MARK: Playing

  private func retry() {
    guard opening != nil else { return }
    keepPlace()
    if hasStarted, let track = selectedVideoTrack { keptTracks.append((track, videoTracks)) }
    if isLive { opening?.options.start = nil }
    guard let request = opening else { return }
    let next = opening(request.source, request.options)
    guard !next.routes.isEmpty else { return }

    // A caller waiting for the failed attempt must still receive its error. The new
    // attempt keeps the queue item and any subtitle files the viewer added.
    isReady = Gate()
    routeFailure = nil
    failure = nil
    setSeekTarget(nil)
    clock.time = next.options.start ?? 0
    isPlaying = true
    opening = next
    announce(.loading)
    startNextRoute()
  }

  /// Play as soon as the source is ready. After the end it starts over. After a failure
  /// it tries again at the same place, or at the live edge.
  public func play() {
    if failure != nil {
      retry()
      return
    }
    guard let route else { return }
    pausedBySystem = nil
    // Whoever goes somewhere else first wants to play from there.
    if route.status == .ended, !(seekTarget.map(isBeforeEnd) ?? false),
      let start = timeline?.seekableRange.lowerBound
    {
      seek(to: start)
    }
    isPlaying = true
    route.play()
    updateSystem()
  }

  /// Stop at this position until somebody calls ``play()``. After an interruption by the system,
  /// playback does not go on by itself either.
  public func pause() {
    isInterrupted = false
    pausedBySystem = nil
    (hasWatched, isPlaying) = (false, false)
    route?.pause()
    showPosition()
    updateSystem()
  }

  /// Play if it is paused, and pause if it plays.
  public func togglePlayback() { isPlaying ? pause() : play() }

  /// Go to a position, and come back once it is there.
  ///
  /// Whoever plays goes on playing there, also after the end, unless somebody paused since.
  /// Whoever has paused stays paused.
  ///
  /// A newer seek takes the place of this one, which then returns as well. A paused player
  /// without a connection tries once to get the media, and throws if that fails. It is at
  /// the new position all the same, and ``play()`` goes on from there.
  public func seek(to time: TimeInterval) async throws(PlaybackError) {
    var route = try openRoute()
    guard time.isFinite else { throw PlaybackError(.invalidSource, "\(time) is no position.") }
    let target = reachable(time)
    seekNumber += 1
    let number = seekNumber
    let session = isReady
    leave(for: target)
    // What begins right there is still to come.
    heardUntil = target.nextDown
    defer {
      if number == seekNumber {
        setSeekTarget(nil)
        showPosition()
        updateSystem()
        if needsRefill { refill() }
      }
    }
    while true {
      var problem: PlaybackError?
      do throws(PlaybackError) { try await route.seek(to: target) } catch { problem = error }
      if session === isReady {
        guard number == seekNumber else { return }
        // If another route goes on for this one, the seek is for that one as well.
        if let next = self.route, next !== route {
          route = next
          continue
        }
      }
      if let problem { throw problem }
      break
    }
    if number == seekNumber { tell(.seeked(to: target)) }
  }

  /// Go to a position without waiting for it.
  public func seek(to time: TimeInterval) {
    guard route != nil, failure == nil, time.isFinite else { return }
    // A skip right after this counts from here, although the seek did not start yet. And a
    // timeline that somebody dragged stays where the finger was.
    leave(for: reachable(time))
    Task { [session = isReady] in
      // Another source may have opened in the meantime.
      if session === isReady { try? await seek(to: time) }
    }
  }

  /// The route goes on by itself after the end.
  private func leave(for target: TimeInterval) {
    setSeekTarget(target)
    clock.time = target
    if hasWatched, isBeforeEnd(target) { (hasWatched, isPlaying) = (false, true) }
  }

  private func isBeforeEnd(_ time: TimeInterval) -> Bool {
    timeline.map { time < $0.seekableRange.upperBound } ?? false
  }

  /// What plays the source that is open now.
  private func openRoute() throws(PlaybackError) -> any Route {
    if let failure { throw failure }
    guard let route else { throw PlaybackError(.invalidSource, "Nothing is open.") }
    return route
  }

  /// Where ``step(_:)`` goes.
  public enum StepDirection: Sendable {
    /// To the picture before this one.
    case backward
    /// To the next picture.
    case forward
  }

  /// Whether the player can go from picture to picture. A broadcast only goes on.
  public var canStep: Bool {
    failure == nil && interstitial == nil && pictureSize != nil && route?.canStep == true
  }

  /// Pause and go to the next picture, or to the one before, and come back with its time.
  ///
  /// It follows the times in the media, so it finds every picture at any frame rate. Nil
  /// means that there is no picture in this direction.
  @discardableResult public func step(
    _ direction: StepDirection
  ) async throws(PlaybackError) -> TimeInterval? {
    let route = try openRoute()
    // The pictures of the stream are not on the screen now.
    guard interstitial == nil else { return nil }
    guard route.canStep else {
      throw PlaybackError(.unsupported, "This source has no single pictures to go to.")
    }
    if isPlaying || hasWatched { pause() }
    seekNumber += 1
    let number = seekNumber
    defer {
      if number == seekNumber {
        setSeekTarget(nil)
        showPosition()
        updateSystem()
      }
    }
    steps += 1
    defer { steps -= 1 }
    let time = try await route.step(direction)
    if number == seekNumber, let time { tell(.seeked(to: time)) }
    return time
  }

  /// Pause and go to the next picture, or to the one before, without waiting for it.
  public func step(_ direction: StepDirection) {
    Task { [session = isReady] in
      if session === isReady { _ = try? await step(direction) }
    }
  }

  /// Whether the player is on its way to another position.
  var isMoving: Bool { seekTarget != nil || steps > 0 }

  private func reachable(_ time: TimeInterval) -> TimeInterval {
    guard let range = timeline?.seekableRange else { return max(time, 0) }
    return min(max(time, range.lowerBound), range.upperBound)
  }

  /// Go on this many seconds later, or earlier for a negative number. Several in a row
  /// add up.
  public func skip(by seconds: TimeInterval) {
    // In a break there is nothing before or after to go to.
    if interstitial == nil { seek(to: currentTime + seconds) }
  }

  /// Go to where a live stream is now, or to a place this many seconds behind it.
  public func seekToLive(behind seconds: TimeInterval = 0) {
    if let timeline, timeline.isLive { seek(to: timeline.liveEdge - max(0, seconds)) }
  }

  /// What happens, for as long as the player exists.
  public var events: AsyncStream<PlaybackEvent> { hub.stream() }

  // MARK: The clock

  private func setSeekTarget(_ target: TimeInterval?) {
    if seekTarget != target { seekTarget = target }
  }

  private func startTicking() {
    guard ticker == nil else { return }
    ticker = Task { [weak self] in
      while !Task.isCancelled {
        self?.showPosition()
        self?.stayInSection()
        try? await Task.sleep(for: self?.nextTick ?? .zero)
      }
    }
  }

  private var nextTick: Duration {
    let moves =
      externalCues.contains { $0.frame != nil } || secondExternalCues.contains { $0.frame != nil }
    let interval = moves ? 1.0 / 30 : 0.1
    guard let end = repeatedSection?.upperBound, let route, route.actualRate > 0 else {
      return .seconds(interval)
    }
    return .seconds(min(max((end - route.position) / route.actualRate, 0.001), interval))
  }

  private func stayInSection() {
    guard let section = repeatedSection, seekTarget == nil, let position = route?.position,
      position >= section.upperBound
    else { return }
    seek(to: section.lowerBound)
  }

  private func stopTicking() {
    ticker?.cancel()
    ticker = nil
    showPosition()
  }

  private func showPosition() {
    guard hasStarted, seekTarget == nil, let position = route?.position, position.isFinite else {
      return
    }
    if clock.time != position { clock.time = position }
    announceDateRanges(until: position)
    showExternalCues()
  }

  private var external: ExternalSubtitles? {
    externalSubtitles.first { $0.track.id == externalChoice }
  }

  /// Get the file that the viewer chose, unless it is here.
  private func loadExternalCues(second: Bool = false) {
    (second ? secondaryLoad : externalLoad)?.cancel()
    guard let source = second ? secondary : external,
      source.document == nil, let file = source.file, let opening
    else { return }
    let track = source.track
    let task = Task { [weak self, duration] in
      let found: Result<SubtitleDocument, PlaybackError>
      do throws(PlaybackError) {
        found = .success(try await file.read(for: opening.source, duration: duration))
      } catch {
        found = .failure(error)
      }
      if !Task.isCancelled { self?.receive(found, for: track) }
    }
    if second { secondaryLoad = task } else { externalLoad = task }
  }

  private func receive(_ found: Result<SubtitleDocument, PlaybackError>, for track: MediaTrack) {
    switch found {
    case .success(let document):
      if let index = externalSubtitles.firstIndex(where: { $0.track.id == track.id }) {
        externalSubtitles[index].document = document
        if case .pictures(let images) = document {
          externalSubtitles[index].track.codec = images.codec
        }
      }
      showExternalCues()
    case .failure(let error):
      if secondaryChoice == track.id { secondarySubtitleTrack = nil } else { externalChoice = nil }
      tell(.subtitlesFailed(track, error))
    }
    updateWindowText()
  }

  private func showExternalCues() {
    let lines = secondary?.timeline?.active(at: clock.time - secondarySubtitleDelay) ?? []
    if secondExternalCues != lines { secondaryCues = lines }
    let cues = external?.timeline?.active(at: clock.time - subtitleDelay) ?? []
    if externalCues != cues { externalCues = cues }
  }

  // MARK: Tracks

  private func tracks(of kind: MediaTrack.Kind) -> [MediaTrack] {
    route?.tracks.filter { $0.kind == kind } ?? []
  }

  private func track(chosen kind: MediaTrack.Kind) -> MediaTrack? {
    route?.chosen[kind].flatMap { id in route?.tracks.first { $0.id == id } }
  }

  private func playingTrack(_ kind: MediaTrack.Kind) -> MediaTrack? {
    route?.playing[kind].flatMap { id in route?.tracks.first { $0.id == id } }
  }

  // MARK: The screen

  var pictureFormat: PictureFormat? { (route as? EngineRoute)?.pictureFormat }

  /// Where the beginning of the source is on the clock of the layer.
  var clockOffset: TimeInterval { (route as? EngineRoute)?.offset ?? 0 }

  /// The layer that a view puts on the screen.
  var surface: Surface? { route?.surface }

  private var second: SecondPlayer? { (route as? EngineRoute)?.second }

  /// The player that a view shows over this one, during a break in the stream.
  var overlay: Player? { second?.visible }

  @ObservationIgnored private var isInBackground = false

  func pictureInPictureChanged() {
    updatePicture()
    updateWindowText()
  }

  @ObservationIgnored var windowStyle = WindowText()

  var hasWindowText: Bool {
    (route as? EngineRoute)?.hasWindowText == true || classic?.windowCaptions != nil
  }

  func setWindowText(_ text: WindowText?) {
    if let engine = route as? EngineRoute { return engine.setWindowText(text) }
    guard let output = classic, output.software != nil, text != nil || output.windowCaptions != nil
    else {
      return
    }
    output.windowCaptions = text.map(WindowCaptions.init)
    refill()
  }

  /// The picture of a seek on its way can still have the captions from before.
  @ObservationIgnored private var needsRefill = false

  /// The reader has no new frame to deliver while paused. Refill at the same
  /// position only for a seekable film and never interrupt an outstanding seek.
  private func refill() {
    needsRefill = seekTarget != nil
    guard !needsRefill, classic != nil, status == .paused, !isPlaying,
      timeline?.seekableRange != nil
    else { return }
    seek(to: currentTime)
  }

  func updateWindowText() {
    let track = selectedSubtitleTrack
    let bitmap = ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"]
    let text = track.map { !bitmap.contains($0.codec) } ?? false
    let small = pictureInPicture.isActive
    guard
      external?.pictures != nil || secondary?.pictures != nil
        || (small && (text || secondaryChoice != nil))
    else {
      setWindowText(nil)
      return
    }
    var lines = windowStyle
    lines.pictures = external?.pictures
    if let second = secondary?.pictures {
      lines.pictures = DiscSubtitles(
        first: lines.pictures, second: second, delay: secondarySubtitleDelay - subtitleDelay)
    }
    lines.primary = small ? external?.timeline : nil
    lines.embeddedPrimary = small && external == nil
    lines.delay = subtitleDelay
    lines.secondary = small ? secondary?.timeline : nil
    lines.embeddedSecondary = small && secondaryChoice?.isExternal == false
    lines.secondaryDelay = secondarySubtitleDelay
    setWindowText(lines)
  }

  /// Whether the source has begun and has no picture. AVPlayer says that too early.
  var hasOnlySound: Bool {
    guard let route, route.kind != .system, pictureSize == nil else { return false }
    return switch route.status {
    case .playing, .paused, .buffering: videoTracks.isEmpty
    default: false
    }
  }

  /// In the background only the small window still needs pictures. Sound goes on if the
  /// application may play it there.
  private func updatePicture() {
    let isSuspended = isInBackground && !pictureInPicture.isActive || isHidden
    (route as? EngineRoute)?.suspendPicture(isSuspended)
    second?.setHidden(isSuspended)
  }

  /// Nobody sees the player that this one belongs to.
  @ObservationIgnored var isHidden = false {
    didSet { if isHidden != oldValue { updatePicture() } }
  }

  /// Pixels that the picture covers. More of them would only cost data.
  @ObservationIgnored var surfaceSize: (width: UInt32, height: UInt32) = (0, 0) {
    didSet {
      let size = surfaceSize
      guard size != oldValue else { return }
      prefer { $0.surface = size }
      second?.setSurfaceSize(size)
    }
  }

  /// Also for what comes next.
  private func prefer(_ change: (inout CorePreferences) -> Void) {
    for case let engine as EngineRoute in routes { engine.prefer(change) }
  }
}

/// Tells any number of listeners the same.
final class Broadcast<Element: Sendable>: Sendable {
  private let listeners = Mutex<[UUID: AsyncStream<Element>.Continuation]>([:])

  func stream() -> AsyncStream<Element> {
    let (stream, continuation) = AsyncStream<Element>.makeStream()
    let id = UUID()
    listeners.withLock { $0[id] = continuation }
    continuation.onTermination = { [weak self] _ in
      _ = self?.listeners.withLock { $0.removeValue(forKey: id) }
    }
    return stream
  }

  func send(_ element: Element) {
    for listener in listeners.withLock({ Array($0.values) }) { listener.yield(element) }
  }

  deinit { for listener in listeners.withLock({ Array($0.values) }) { listener.finish() } }
}

extension CoreSource {
  fileprivate init(_ source: MediaSource, _ options: PlaybackOptions) {
    self.init(address: source.url ?? Loader.supplied)
    backups = source.backups
    kind =
      switch source.kind {
      case .stream: .stream
      case .file: .file
      case nil: .unknown
      }
    start = options.start.flatMap(MediaTime.init(seconds:))
    isNearby = source.isNearby
    playsBreaks = options.playsInterstitials
    if let data = options.clientData {
      content = data.contentID
      session = data.sessionID ?? UUID().uuidString
      usesHeaders = data.usesHeaders
    }
  }
}

extension Loader {
  /// Reads the source, or a file that belongs to it.
  init(_ source: MediaSource, for file: URL? = nil) {
    let url = source.url ?? Self.supplied
    var web = WebTransport(headers: source.headers, origin: Origin(url))
    if let prepare = source.prepareRequest {
      web.prepare = { try await prepare($0, RequestPurpose($1)) }
    }
    self.init(source: file ?? url, web: web)
    switch source.origin {
    case .bytes(let bytes): self.bytes = bytes
    // A file beside a download is not a part of it.
    case .stored(let media): stored = file == nil ? media : nil
    case .url, .asset: break
    }
  }
}

extension RequestPurpose {
  init(_ reason: Fetch.Reason) {
    self =
      switch reason {
      case .manifest: .manifest
      case .media: .media
      case .key: .key
      case .text: .subtitles
      case .preview: .preview
      case .service: .service
      }
  }
}

extension MediaSource {
  fileprivate var mayUseEngineEqualizer: Bool {
    // A downloaded MP4 comes back as a local byte source without its URL.
    if case .bytes = origin { return true }
    guard let url else { return false }
    return ["mp4", "m3u8"].contains(url.pathExtension.lowercased())
  }
}
