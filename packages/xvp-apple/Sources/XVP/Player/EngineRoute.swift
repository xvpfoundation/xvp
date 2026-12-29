import AVFoundation
import CoreImage
import Observation
import VideoToolbox

/// The layer, the renderers and the clock of a player. They outlive a source, so a view
/// or a small window keeps showing the player when the next one opens.
@MainActor final class Stage {
  let layer = AVSampleBufferDisplayLayer()
  let pipeline: Pipeline
  private var number = 0
  /// The route that plays, and the one that follows it.
  private var listeners: [Int: (Pipeline.Report.Content) -> Void] = [:]

  init() {
    // On a Mac this is off unless somebody asks for it.
    layer.preventsDisplaySleepDuringVideoPlayback = true
    pipeline = Pipeline(screen: Screen(layer))
    let reports = pipeline.reports
    Task { [weak self] in
      for await report in reports { self?.listeners[report.source]?(report.content) }
    }
  }

  /// Hear everything that the pipeline says about the source with the number that this returns.
  func enter(_ listener: @escaping (Pipeline.Report.Content) -> Void) -> Int {
    number += 1
    listeners[number] = listener
    return number
  }

  func leave(_ number: Int) { listeners[number] = nil }

  /// The pictures of every source that came too late until now.
  func dropped() async -> Int {
    await layer.sampleBufferRenderer.videoPerformanceMetrics?.numberOfDroppedFrames ?? 0
  }
}

/// Plays with the engine in Rust and the decoders of Apple.
@MainActor @Observable final class EngineRoute: Route {
  let kind = PlaybackRoute.engine
  private(set) var status = PlaybackStatus.loading
  private(set) var timeline: MediaTimeline?
  private(set) var info = MediaInfo()
  private(set) var tracks: [MediaTrack] = []
  private(set) var twoSubtitles = false
  private(set) var playing: [MediaTrack.Kind: MediaTrack.ID] = [:]
  private(set) var chosen: [MediaTrack.Kind: MediaTrack.ID] = [:]
  private(set) var cues: [XVPCue] = []
  private(set) var secondCues: [XVPCue] = []
  private(set) var buffered: [Range<TimeInterval>] = []
  private(set) var dateRanges: [DateRange] = []
  private(set) var pictureFormat: PictureFormat?
  /// Shows the breaks of the stream.
  let second: SecondPlayer?

  @ObservationIgnored let stage: Stage
  @ObservationIgnored private var number = 0
  /// Where the timeline of the source begins on the clock.
  @ObservationIgnored private(set) var offset: TimeInterval = 0
  /// What the source has marked before its turn. Nil from then on.
  @ObservationIgnored private var early: [TimedMetadata]?
  /// How it goes, while the viewer waits for the turn of this source. What the pipeline says
  /// until then can be older than that wish.
  @ObservationIgnored private var earlyStatus: PlaybackStatus?
  /// Whether the source is over soon.
  @ObservationIgnored private(set) var isEnding = false
  @ObservationIgnored private(set) var preferences: CorePreferences
  @ObservationIgnored private var subtitleDelay = MediaTime.zero
  @ObservationIgnored private var audioDelay: TimeInterval = 0
  @ObservationIgnored private var startDate: Date?
  @ObservationIgnored private var landing = Gate()
  @ObservationIgnored private var seekNumber = 0
  private enum Seek {
    case waiting
    /// The end can be from before the seek. It counts only if nothing else comes.
    case ended
    /// On a change of route the clock can arrive before the first playback status.
    case landed
  }
  @ObservationIgnored private var seekState: Seek?
  @ObservationIgnored private var stepped: TimeInterval?
  /// Asking for it takes a moment, so it is kept.
  @ObservationIgnored private var decoder:
    (format: CMFormatDescription, kind: PlaybackStatistics.VideoDecoder?)?
  /// What the layer had dropped before the turn of this source. It never begins anew.
  @ObservationIgnored private var droppedBefore: Task<Int, Never>?
  @ObservationIgnored private let previews = PreviewDecoder()
  /// The next one to decode. Only the last counts of those that wait.
  @ObservationIgnored private var nextPreview: CorePreview?
  @ObservationIgnored private var previewing: Task<Void, Never>?
  @ObservationIgnored private let isFile: Bool
  @ObservationIgnored private let report: (RouteChange) -> Void

  var surface: Surface? { .samples(stage.layer) }
  var pictureSize: CGSize? { pictureFormat?.size }
  var position: TimeInterval {
    let position = stage.pipeline.clock.currentTime().seconds - offset
    // Sound that comes later goes on for a moment after the last picture.
    guard audioDelay > 0, let timeline, !timeline.isLive else { return position }
    return min(position, timeline.seekableRange.upperBound)
  }
  var actualRate: Double { Double(stage.pipeline.clock.rate) }
  var isLive: Bool { timeline?.isLive ?? false }

  /// A source that follows waits until the one that plays is over, or for ``skipToThis()``.
  init(
    _ source: CoreSource, loader: Loader, preferences: CorePreferences, stage: Stage,
    playing: Bool, follows: Bool, second: SecondPlayer?, report: @escaping (RouteChange) -> Void
  ) {
    self.stage = stage
    self.second = second
    self.preferences = preferences
    self.report = report
    isFile = source.isNearby
    early = follows ? [] : nil
    let number = stage.enter { [weak self] in self?.receive($0) }
    self.number = number
    stage.pipeline.perform {
      if follows {
        $0.prepare(source, number: number, downloader: loader, preferences: preferences)
      } else {
        $0.open(
          source, number: number, downloader: loader, preferences: preferences, playing: playing)
      }
    }
    second?.answer = { [pipeline = stage.pipeline] ad, event in
      pipeline.perform { $0.second(ad, event, number) }
    }
    if !follows { begin() }
  }

  func receive(_ content: Pipeline.Report.Content) {
    switch content {
    case .buffered(let buffered): self.buffered = buffered
    case .picture(let format): pictureFormat = format
    // An older seek can arrive while a newer one is on its way.
    case .landed(let number):
      guard number == seekNumber else { return }
      if status == .loading, seekState == .waiting {
        seekState = .landed
      } else {
        land()
      }
    case .missed(let number):
      let error = PlaybackError(.network, "The media at this position cannot be loaded.")
      if number == seekNumber { land(.failure(error)) }
    case .stepped(let time): stepped = time
    case .ending(let isEnding):
      self.isEnding = isEnding
      report(.ending)
    case .tookOver(let time):
      offset = time.seconds
      if let status = earlyStatus {
        earlyStatus = nil
        change(status)
      } else {
        report(.tookOver)
        begin()
      }
    case .dropped: report(.dropped)
    case .news(let news): receive(news)
    }
  }

  private func receive(_ news: News) {
    switch news {
    case .status(let status):
      // The reason comes by itself, right after this.
      guard status != .failed else { return }
      if seekState == .waiting || seekState == .ended {
        seekState = status == .ended ? .ended : .waiting
        if seekState == .ended { return }
      }
      change(PlaybackStatus(status))
      if seekState == .landed, self.status != .loading { land() }
    case .timeline(let timeline): self.timeline = MediaTimeline(timeline, startDate: startDate)
    case .date(let date):
      startDate = date
      timeline?.startDate = date
    case .offer(let offer):
      tracks = offer.tracks
      twoSubtitles = offer.twoSubtitles == true
    case .chosen(let lane, let index):
      let kind = lane == .picture ? MediaTrack.Kind.video : .audio
      playing[kind] = MediaTrack.ID(kind: kind, index: index)
    case .cues(let cues): self.cues = cues
    case .secondCues(let cues): secondCues = cues
    case .metadata(let metadata):
      if let range = DateRange(metadata) { add(range) }
      if early != nil { early?.append(metadata) } else { report(.metadata(metadata)) }
    case .sessionData(let data): info.sessionData = data.compactMap(SessionData.init)
    case .about(let about):
      info.tags = about.tags
      info.chapters = about.chapters
    case .cover(let image): info.artwork = image
    case .second(let order):
      second?.obey(order)
      report(.interstitial)
    case .preview(let preview): show(preview)
    // The pipeline tells a seek that waits.
    case .lost: break
    case .declined(let reason): report(.declined(PlaybackError(.unsupported, reason)))
    case .failed(let failure):
      var error = PlaybackError(failure)
      // The disk answers like a server.
      if isFile, error.reason == .refused(status: 404) {
        error = PlaybackError(.missing, "The file is not there.")
      }
      if status == .loading, error.mayPlayElsewhere {
        report(.declined(error))
      } else {
        change(.failed(error))
        landing.open(.failure(error))
      }
    }
  }

  /// A playlist can say more about a stretch later, such as where it ends.
  private func add(_ range: DateRange) {
    var ranges = dateRanges
    var range = range
    if let index = ranges.firstIndex(where: { $0.id == range.id }) {
      range = range.adding(to: ranges.remove(at: index))
    }
    if let timeline, timeline.isLive {
      ranges.removeAll { ($0.end ?? $0.start) < timeline.seekableRange.lowerBound }
    }
    let place = ranges.firstIndex { $0.start > range.start } ?? ranges.endIndex
    ranges.insert(range, at: place)
    dateRanges = ranges
  }

  private func land(_ outcome: Gate.Outcome = .success(())) {
    if seekState == .ended { change(.ended) }
    seekState = nil
    landing.open(outcome)
  }

  /// It is the turn of this source.
  private func begin() {
    let metadata = early ?? []
    early = nil
    droppedBefore = Task { [stage] in await stage.dropped() }
    for metadata in metadata { report(.metadata(metadata)) }
  }

  private func change(_ status: PlaybackStatus) {
    if earlyStatus != nil {
      // The turn of a source that failed may never come.
      guard case .failed = status else {
        earlyStatus = status
        return
      }
      earlyStatus = nil
    }
    guard self.status != status else { return }
    self.status = status
    report(.status(status))
  }

  /// Tell the pipeline something about this source.
  private func perform(_ work: @escaping @Sendable (isolated Pipeline, Int) -> Void) {
    stage.pipeline.perform { [number] in work($0, number) }
  }

  func play() { perform { $0.play(true, $1) } }
  func pause() { perform { $0.play(false, $1) } }

  /// Play this source now, although the one before it is not over.
  func skipToThis() {
    (earlyStatus, status) = (status, .loading)
    begin()
    perform { $0.skip(to: $1) }
  }

  /// Let go of this source, unless it plays by now. It says which of the two it is.
  func drop() { perform { $0.drop($1) } }

  func seek(to time: TimeInterval) async throws(PlaybackError) {
    guard let target = MediaTime(seconds: time) else {
      throw PlaybackError(.invalidSource, "\(time) is not a position.")
    }
    // A newer seek takes the place of the last one, which nobody has to wait for.
    landing.open()
    seekNumber += 1
    seekState = .waiting
    let number = seekNumber
    let isSeen = stage.layer.isSeen
    perform { $0.seek(to: target, number: number, isSeen: isSeen, of: $1) }
    try await landing.wait()
  }

  var canStep: Bool { timeline != nil }

  func step(_ direction: Player.StepDirection) async throws(PlaybackError) -> TimeInterval? {
    landing.open()
    seekNumber += 1
    seekState = .waiting
    let number = seekNumber
    perform { $0.step(forward: direction == .forward, number: number, of: $1) }
    try await landing.wait()
    return number == seekNumber ? stepped : nil
  }

  func setRate(_ rate: Double) { perform { $0.setRate(rate, $1) } }

  private var equalizer: XVPEqualizer?

  func setEqualizer(_ change: XVPEqualizer?) {
    guard change != equalizer else { return }
    equalizer = change
    perform { $0.setEqualizer(change, $1) }
  }

  /// Play the sound this many seconds later than the pictures.
  func setAudioDelay(_ delay: TimeInterval) {
    guard delay != audioDelay, let time = MediaTime(seconds: delay) else { return }
    audioDelay = delay
    perform { $0.setAudioDelay(time, $1) }
    second?.player.audioDelay = delay
  }

  func setVolume(_ volume: Float, isMuted: Bool) {
    stage.pipeline.perform { $0.setVolume(volume, isMuted: isMuted) }
    second?.setVolume(volume, isMuted: isMuted)
  }

  #if os(macOS)
    /// The device that has the sound now, nil for the default.
    var soundDevice: String? { get async { await stage.pipeline.soundDevice } }

    func setAudioOutput(_ watch: MacAudioWatch?) throws {
      let device = watch?.output?.uid
      stage.pipeline.perform { $0.setAudioOutput(device) }
      try second?.player.play(on: watch)
    }
  #endif

  func skipBreak() { perform { $0.skipBreak($1) } }

  func choose(_ track: MediaTrack.ID?, of kind: MediaTrack.Kind) {
    chosen[kind] = track
    let index = track?.index
    let delay = subtitleDelay
    perform {
      switch kind {
      case .video: $0.select(index, for: .picture, $1)
      case .audio: $0.select(index, for: .sound, $1)
      case .subtitles: $0.selectSubtitle(index, delay: delay, $1)
      }
    }
  }

  private(set) var hasWindowText = false

  func setWindowText(_ text: WindowText?) {
    guard text != nil || hasWindowText else { return }
    hasWindowText = text != nil
    perform { $0.setWindowText(text, $1) }
  }

  func selectSecondSubtitle(_ index: Int?, delay: TimeInterval) {
    let delay = MediaTime(seconds: delay) ?? .zero
    perform { $0.selectSecondSubtitle(index, delay: delay, $1) }
  }

  func setSubtitleDelay(_ delay: TimeInterval) {
    subtitleDelay = MediaTime(seconds: delay) ?? .zero
    if let track = chosen[.subtitles] { choose(track, of: .subtitles) }
  }

  func preview(at time: TimeInterval?) {
    if time == nil {
      previewing?.cancel()
      (previewing, nextPreview) = (nil, nil)
      Task { [previews] in await previews.rest() }
    }
    let target = time.flatMap(MediaTime.init(seconds:))
    perform { $0.preview(at: target, $1) }
  }

  private func show(_ preview: CorePreview?) {
    nextPreview = preview
    guard let preview else {
      report(.preview(nil))
      return
    }
    // An exact picture can take a while, and the viewer is somewhere else by now.
    if previewing != nil { return previews.hurry() }
    previewing = Task { [weak self, previews] in
      var next: CorePreview? = preview
      while let preview = next {
        self?.nextPreview = nil
        let image = await previews.image(preview)
        guard let self, !Task.isCancelled else { return }
        // Somebody who moves along the timeline sees every picture that is done.
        if let image { report(.preview(image)) }
        next = nextPreview
      }
      self?.previewing = nil
    }
  }

  func snapshot() async -> CGImage? {
    guard let pixels = stage.layer.sampleBufferRenderer.displayedPixelBuffer() else { return nil }
    guard pixels.pixelShape == 1 else {
      return await ThumbnailContext.render(CIImage(cvPixelBuffer: pixels), maximumSize: 4096)
    }
    var image: CGImage?
    VTCreateCGImageFromCVPixelBuffer(pixels, options: nil, imageOut: &image)
    return image
  }

  func statistics() async -> PlaybackStatistics {
    var statistics = PlaybackStatistics()
    if let health = await stage.pipeline.health(of: number) {
      statistics.bufferedAhead = health.core.buffered
      statistics.networkSpeed = health.core.speed
      statistics.bytesReceived = health.core.received
      statistics.bytesInMemory = health.core.kept
      statistics.stalls = health.core.stalls
      statistics.stalledTime = health.core.waited
      statistics.frames = health.frames
    }
    if let before = await droppedBefore?.value {
      statistics.droppedFrames = max(0, await stage.dropped() - before)
    }
    statistics.videoDecoder = await videoDecoder()
    return statistics
  }

  private func videoDecoder() async -> PlaybackStatistics.VideoDecoder? {
    guard let format = pictureFormat?.description else { return nil }
    if let decoder, decoder.format === format { return decoder.kind }
    let kind = await PlaybackStatistics.VideoDecoder(of: format)
    decoder = (format, kind)
    return kind
  }

  /// The system forgot what the outputs had.
  func restore() {
    stage.pipeline.perform {
      $0.restore(.sound)
      $0.restore(.picture)
    }
  }

  /// Decode no pictures while nobody can see them.
  func suspendPicture(_ isSuspended: Bool) {
    stage.pipeline.perform { $0.suspendPicture(isSuspended) }
  }

  /// Get by with little memory for as long as it is scarce.
  func saveMemory(_ isScarce: Bool) { perform { $0.saveMemory(isScarce, $1) } }

  func prefer(_ change: (inout CorePreferences) -> Void) {
    let before = preferences
    change(&preferences)
    let preferences = preferences
    if preferences != before { perform { $0.prefer(preferences, $1) } }
  }

  func close() { close(keepsPicture: false) }

  func close(keepsPicture: Bool) {
    second?.close()
    landing.open(.failure(.cancelled))
    stage.leave(number)
    perform { $0.close($1, keepsPicture: keepsPicture) }
  }

  func finished() async {
    await stage.pipeline.settle()
    await Loader.settle()
  }
}

/// What a route tells its player.
enum RouteChange {
  case status(PlaybackStatus)
  /// Another route may be able to play this.
  case declined(PlaybackError)
  case preview(CGImage?)
  /// A break of the stream begins, ends or changes.
  case interstitial
  case metadata(TimedMetadata)
  /// The source is over soon, so it is time to prepare what follows, or it no longer is.
  case ending
  /// This route followed another one, and plays now.
  case tookOver
  /// This route never played, and somebody let go of it.
  case dropped
}

extension PlaybackStatus {
  fileprivate init(_ status: CoreStatus) {
    self =
      switch status {
      case .loading, .failed: .loading
      case .paused: .paused
      case .playing: .playing
      case .buffering: .buffering
      case .ended: .ended
      case .reconnecting(let attempt): .reconnecting(attempt: attempt)
      }
  }
}

extension MediaTimeline {
  fileprivate init(_ timeline: CoreTimeline, startDate: Date?) {
    let start = timeline.start.seconds
    seekableRange = start...max(start, timeline.end.seconds)
    isLive = timeline.isLive
    liveDistance = timeline.distance.seconds
    self.startDate = startDate
  }
}

extension DateRange {
  /// Nil for an event of DASH.
  fileprivate init?(_ metadata: TimedMetadata) {
    guard metadata.scheme == "EXT-X-DATERANGE" else { return nil }
    self.init(
      id: metadata.id, start: metadata.start, end: metadata.duration.map { metadata.start + $0 },
      kind: metadata.value, attributes: metadata.attributes)
  }

  /// Everything that the playlist said about it, first in one place and then in another.
  fileprivate func adding(to earlier: Self) -> Self {
    Self(
      id: id, start: start, end: end ?? earlier.end, kind: kind.isEmpty ? earlier.kind : kind,
      attributes: earlier.attributes.merging(attributes) { $1 })
  }
}

extension CoreOffer {
  fileprivate var tracks: [MediaTrack] {
    pictures.enumerated().map { MediaTrack($1, .init(kind: .video, index: $0)) }
      + sounds.enumerated().map { MediaTrack($1, .init(kind: .audio, index: $0)) }
      + subtitles.enumerated().map { index, subtitle in
        var track = MediaTrack(id: .init(kind: .subtitles, index: index))
        track.label = subtitle.label
        track.language = subtitle.language
        track.codec = subtitle.service ?? subtitle.codec
        track.isForced = subtitle.forced
        track.isMachineGenerated = subtitle.generated
        track.isTranslation = subtitle.translated
        track.isInsidePicture = subtitle.service != nil
        return track
      }
  }
}

extension SessionData {
  /// Nil if it is in a file whose address is none.
  init?(_ data: CoreSessionData) {
    let content: Content
    if let file = data.file {
      guard let url = URL(string: file) else { return nil }
      content = data.raw ? .file(url) : .json(url)
    } else {
      content = .text(data.value)
    }
    self.init(id: data.id, language: MediaTrack.tag(data.language), content: content)
  }
}

extension MediaTrack {
  fileprivate init(_ quality: CoreOffer.Quality, _ id: ID) {
    self.init(id: id)
    label = quality.label
    language = Self.tag(quality.language)
    codec = quality.mime
    bitrate = quality.bandwidth > 0 ? Int(clamping: quality.bandwidth) : nil
    if let width = quality.width, let height = quality.height {
      size = CGSize(width: width, height: height)
    }
    frameRate = quality.frameRate
    channels = quality.channels
    describesVideo = quality.description
    isMachineGenerated = quality.generated
    isTranslation = quality.translated
    dynamicRange =
      switch quality.range {
      case "SDR": .standard
      case "HLG": .hlg
      case "PQ": .pq
      default: nil
      }
  }
}
