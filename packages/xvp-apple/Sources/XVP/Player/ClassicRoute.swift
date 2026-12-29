import AVFoundation
import CoreImage
import Observation

/// Plays with AVPlayer, or with the reader that has decoders of its own.
@MainActor @Observable final class ClassicRoute: Route {
  let kind: PlaybackRoute
  let player: XVPPlayer
  private var choices: [MediaTrack.Kind: MediaTrack.ID] = [:]
  private let system: SystemItem?
  private var failure: PlaybackError?
  /// Whether it opened, and went to where the application wants to start.
  @ObservationIgnored private var isOpen = false
  /// Whether it can change the sound of this source. AVPlayer cannot, and the reader leaves
  /// some streams to it.
  @ObservationIgnored private(set) var changesSound = false
  /// How the player wants the sound.
  @ObservationIgnored private var sound: SoundChange
  /// What the reader heard about that. Somebody who uses the older player can change the
  /// sound as well, and that counts until the player wants something new.
  @ObservationIgnored private var toldSound: SoundChange
  @ObservationIgnored private var changingSubtitles: Task<Void, Never>?
  @ObservationIgnored private var secondSubtitle: (index: Int?, delay: TimeInterval) = (nil, 0)
  @ObservationIgnored private var changingDelay: Task<Void, Never>?
  @ObservationIgnored private var nextDelay = ContinuousClock.now
  /// The reader leaves the cover out while it plays.
  private var cover: Data?
  @ObservationIgnored private var coverSearch: Task<Void, Never>?
  /// Where to go once it is open.
  @ObservationIgnored private var start: TimeInterval?
  /// Whoever went somewhere before it was open.
  @ObservationIgnored private var landing = Gate()
  /// What the reader played last. It forgets that when it fails or connects again. The route
  /// that goes on needs to know, and nothing on the screen should change until then.
  @ObservationIgnored private var last:
    (media: XVPMedia, timeline: MediaTimeline?, pictureSize: CGSize?)?
  @ObservationIgnored private var tasks: [Task<Void, Never>] = []
  @ObservationIgnored private var previewing: Task<Void, Never>?
  @ObservationIgnored private let report: (RouteChange) -> Void
  @ObservationIgnored private lazy var systemLayer = AVPlayerLayer(player: player.output)

  init(
    _ source: MediaSource, kind: PlaybackRoute, options: PlaybackOptions, playing: Bool,
    report: @escaping (RouteChange) -> Void
  ) {
    self.kind = kind
    let player = XVPPlayer()
    self.player = player
    self.report = report
    let processing = options.processing
    sound = SoundChange(equalizer: processing.equalizer, delay: processing.audioDelay)
    toldSound = sound
    start = options.start
    system = kind == .system ? SystemItem(player: player.output) : nil
    let events = player.events()
    tasks.append(
      Task { [weak self] in
        for await event in events {
          self?.remember()
          // The reader takes no changes during a seek, so this may be the time for them.
          self?.changeSound()
          // Before that, whoever opens it hears how that goes.
          guard case .state = event.kind, let self, self.isOpen else { continue }
          report(.status(self.status))
        }
      })
    tasks.append(
      Task { [weak self] in
        do {
          try await Self.open(source, kind: kind, options: options, playing: playing, in: player)
          // The reader follows the language by itself only in a stream.
          if kind == .reader, let sound = player.media?.sound(for: options) {
            try? await player.select(.audio, id: sound)
          }
          let outcome = await self?.arrive()
          guard !Task.isCancelled, let self, let outcome else { return }
          self.isOpen = true
          self.changesSound = kind == .reader && player.usesSoftwareDecoding
          self.remember()
          self.changeSound()
          report(.status(self.status))
          self.landing.open(outcome)
          if kind == .reader, let film = source.url, film.isFileURL { self.findCover(of: film) }
        } catch is CancellationError {
          return
        } catch {
          let failure = PlaybackError(error)
          self?.failure = failure
          report(failure.mayPlayElsewhere ? .declined(failure) : .status(.failed(failure)))
          self?.landing.open(.failure(failure))
        }
      })
  }

  /// Go to where the application wants to start, or to where somebody went since then. What
  /// cannot seek plays from where it begins.
  private func arrive() async -> Gate.Outcome {
    var outcome = Gate.Outcome.success(())
    while let time = start {
      start = nil
      do throws(PlaybackError) {
        try await go(to: time)
        outcome = .success(())
      } catch {
        outcome = .failure(error)
      }
    }
    return outcome
  }

  private func remember() {
    guard player.state != .failed, let media = player.media else { return }
    last = (media, timeline, pictureSize ?? last?.pictureSize)
  }

  private var media: XVPMedia? { player.media ?? last?.media }

  private func findCover(of film: URL) {
    guard !Task.isCancelled else { return }
    coverSearch = Task { [weak self] in
      let found = await XVPMedia.cover(of: film)
      if let self, let found { cover = found.data }
    }
  }

  private static func open(
    _ source: MediaSource, kind: PlaybackRoute, options: PlaybackOptions, playing: Bool,
    in player: XVPPlayer
  ) async throws {
    var settings = options.processing
    if let limit = options.maximumBitrate { settings.maximumBitrate = UInt64(clamping: limit) }
    if kind == .system { prefer(options, in: player.output) }
    if kind == .reader {
      if let language = options.audioLanguage { settings.audioLanguage = language }
      settings.dashJoinDelay = settings.dashJoinDelay ?? options.liveDistance
      settings.headers.merge(source.headers) { own, _ in own }
      player.prepareRequest = source.prepareRequest
      // The system makes two channels of them where there are only two loudspeakers.
      settings.surround = settings.surround || Self.keepsChannels(source, settings)
    }
    switch source.origin {
    case .asset(let asset, let keys):
      try await player.open(
        asset, keys: keys?.session, autoplay: playing, maximumBitrate: settings.maximumBitrate)
    case .bytes(let bytes): try await player.open(bytes, autoplay: playing, options: settings)
    // Its parts have addresses that only the engine can ask us for.
    case .stored: throw PlaybackError(.unsupported, "Only the engine plays a downloaded stream.")
    case .url(let url):
      let decoding: XVPPlayer.Decoding = kind == .system ? .native : .software
      try await player.open(url, autoplay: playing, decoding: decoding, options: settings)
    }
  }

  /// Six channels become two for the effects that know only two. An address can still turn out
  /// to be HLS, which plays without the reader.
  private static func keepsChannels(_ source: MediaSource, _ settings: XVPOptions) -> Bool {
    guard settings.audioMix == nil, settings.pitchSemitones == 0 else { return false }
    return switch source.origin {
    case .url(let url): url.isFileURL && url.pathExtension.lowercased() != "m3u8"
    case .bytes: true
    case .asset, .stored: false
    }
  }

  /// AVPlayer looks for these itself when it starts.
  private static func prefer(_ options: PlaybackOptions, in output: AVPlayer) {
    guard options.audioLanguage != nil || options.prefersAudioDescription == true else { return }
    output.setMediaSelectionCriteria(
      AVPlayerMediaSelectionCriteria(
        preferredLanguages: options.audioLanguage.map { [$0] },
        preferredMediaCharacteristics: options.prefersAudioDescription == true
          ? [.describesVideoForAccessibility] : nil),
      forMediaCharacteristic: .audible)
  }

  var status: PlaybackStatus {
    if let failure { return .failed(failure) }
    return switch player.state {
    case .idle, .loading: .loading
    case .paused: .paused
    case .buffering: .buffering
    case .playing: .playing
    case .reconnecting: .reconnecting(attempt: player.reconnectAttempts)
    case .ended: .ended
    // Whoever opens it decides what that means.
    case .failed where !isOpen: .loading
    case .failed: .failed(player.error.map(PlaybackError.init) ?? PlaybackError(.damaged, ""))
    }
  }

  var timeline: MediaTimeline? {
    if player.state == .failed { return last?.timeline }
    guard let range = player.seekableRange else { return nil }
    return MediaTimeline(
      seekableRange: range, isLive: player.isLive, liveDistance: player.liveTarget ?? 0)
  }

  var isLive: Bool { player.isLive }

  var info: MediaInfo {
    if let system { return system.info }
    return MediaInfo(
      tags: media?.tags ?? [:], chapters: media?.chapters ?? [], artwork: cover)
  }

  var tracks: [MediaTrack] {
    if let system { return system.tracks }
    guard let media else { return [] }
    let tracks = media.tracks.map(MediaTrack.init)
    guard let sounds = media.streamSounds else { return tracks }
    return sounds + tracks.filter { $0.kind != .audio }
  }

  /// AVPlayer turns subtitles on by itself if the viewer asked for that in the settings.
  var chosen: [MediaTrack.Kind: MediaTrack.ID] {
    guard let system else { return choices }
    return choices.merging([.subtitles: system.playing[.subtitles]].compactMapValues(\.self)) {
      $1
    }
  }

  var playing: [MediaTrack.Kind: MediaTrack.ID] {
    if let system { return system.playing }
    let selected = (media?.tracks ?? []).filter(\.selected).map(MediaTrack.init)
    var playing = Dictionary(selected.map { ($0.kind, $0.id) }) { first, _ in first }
    if let media, let sounds = media.streamSounds {
      playing[.audio] =
        sounds.first { media.dash?.audioLanguages[$0.id.index] == media.dash?.audioLanguage }?.id
    }
    return playing
  }

  /// Nothing while the picture already carries them.
  var cues: [XVPCue] { player.drawsCaptions ? [] : player.activeCues }
  var buffered: [Range<TimeInterval>] { player.bufferedRanges }
  var position: TimeInterval { player.software?.position ?? player.output.currentTime().seconds }
  var actualRate: Double { player.state == .playing ? Double(player.playbackRate) : 0 }

  var pictureSize: CGSize? {
    if let system { return system.size }
    // The first picture tells the shape of its pixels, and the size of a broadcast. Nobody
    // announces that, but the state changes then.
    _ = player.state
    if let size = player.software?.pictureSize { return size }
    let track = player.media?.tracks.first { $0.kind == .video && $0.selected }
    guard let track, track.width > 0, track.height > 0 else {
      return player.media == nil ? last?.pictureSize : nil
    }
    return CGSize(width: track.width, height: track.height)
  }

  var surface: Surface? {
    if let software = player.software { return .samples(software.layer) }
    // The reader leaves some streams to AVPlayer, and nobody knows that before it is ready.
    if kind == .reader, [.idle, .loading].contains(player.state) { return nil }
    return .system(systemLayer)
  }

  func play() { player.play() }
  func pause() { player.pause() }

  func seek(to time: TimeInterval) async throws(PlaybackError) {
    if isOpen { return try await go(to: time) }
    // A newer seek takes the place of the last one, which nobody has to wait for.
    landing.open()
    start = time
    try await landing.wait()
  }

  private func go(to time: TimeInterval) async throws(PlaybackError) {
    do {
      try await player.seek(to: time)
    } catch is CancellationError {
      // A newer seek took the place of this one.
    } catch {
      // Another route may go on, so the player hears of it before whoever waits here.
      if case .failed = status { report(.status(status)) }
      throw PlaybackError(error)
    }
  }

  var canStep: Bool { !player.isLive }

  func step(_ direction: Player.StepDirection) async throws(PlaybackError) -> TimeInterval? {
    do {
      return switch direction {
      case .forward: try await player.stepForward()
      case .backward: try await player.stepBackward()
      }
    } catch is CancellationError {
      return nil
    } catch {
      throw PlaybackError(error)
    }
  }

  func setRate(_ rate: Double) { player.setAnyRate(Float(rate)) }

  func setVolume(_ volume: Float, isMuted: Bool) {
    player.volume = volume
    player.isMuted = isMuted
  }

  #if os(macOS)
    func setAudioOutput(_ watch: MacAudioWatch?) throws { try player.setAudioOutput(watch) }
  #endif

  func choose(_ track: MediaTrack.ID?, of kind: MediaTrack.Kind) {
    if let system {
      choices[kind] = kind == .subtitles ? nil : track
      return system.choose(track?.index, of: kind)
    }
    if kind == .subtitles, let track {
      guard track.kind == kind, tracks.contains(where: { $0.id == track }) else { return }
    }
    choices[kind] = track
    if kind == .subtitles, player.software != nil, !player.isLive, media?.dash == nil,
      player.options.mode != .progressive
    {
      changeSubtitles()
      return
    }
    tasks.append(Task { [player] in try? await player.select(track, of: kind) })
  }

  func selectSecondSubtitle(_ index: Int?, delay: TimeInterval) {
    secondSubtitle = (index, delay)
    changeSubtitles()
  }

  // Restarting the reader clears its inventory. Apply both choices in one restart.
  private func changeSubtitles() {
    guard changingSubtitles == nil else { return }
    changingSubtitles = Task { [weak self] in
      guard let self, !Task.isCancelled else { return }
      changingSubtitles = nil
      player.selectSubtitles(
        choices[.subtitles]?.index, second: secondSubtitle.index, delay: secondSubtitle.delay)
    }
  }

  /// Choose a track, and come back once it plays.
  func take(_ track: MediaTrack.ID?, of kind: MediaTrack.Kind) async throws(PlaybackError) {
    // AVPlayer does it at once.
    guard system == nil else { return choose(track, of: kind) }
    choices[kind] = track
    do {
      try await player.select(track, of: kind)
    } catch is CancellationError {
      // Something newer took the place of this one.
    } catch {
      throw PlaybackError(error)
    }
  }

  /// Come back once a television has the picture. This fails if it is a speaker after all.
  func awaitTelevision() async throws {
    await system?.learnTracks()
    let deadline = ContinuousClock.now + .seconds(5)
    while !player.isVideoPlayingExternally {
      guard ContinuousClock.now < deadline else {
        throw PlaybackError(.unsupported, "No television takes the picture.")
      }
      try await Task.sleep(for: .milliseconds(20))
    }
  }

  /// At the end this does nothing, because ``play()`` would start over.
  func setPlaying(_ isPlaying: Bool) {
    guard isPlaying != player.wantsPlayback, status != .ended else { return }
    isPlaying ? play() : pause()
  }

  /// Play or pause, and come back once the reader does it and has the picture for where it is.
  func follow(isPlaying: Bool) async throws {
    setPlaying(isPlaying)
    let deadline = ContinuousClock.now + .seconds(10)
    while isBehind(isPlaying: isPlaying) {
      guard ContinuousClock.now < deadline else {
        throw PlaybackError(.unsupported, "The reader does not get there in time.")
      }
      try await Task.sleep(for: .milliseconds(5))
    }
  }

  private func isBehind(isPlaying: Bool) -> Bool {
    switch status {
    case .idle, .ended, .failed: false
    case .loading, .buffering, .reconnecting: true
    case .paused: isPlaying || needsPicture
    case .playing: needsPicture
    }
  }

  private var needsPicture: Bool {
    guard let software = player.software, software.videoFrames == 0, !software.drained else {
      return false
    }
    return player.media?.tracks.contains { $0.kind == .video && $0.selected } == true
  }

  /// The last route may have found a cover where this one does not look for it.
  func keepCover(of info: MediaInfo) { cover = cover ?? info.artwork }

  // MARK: The sound

  /// Change the sound as soon as the reader can do that. The last of many changes counts.
  func setSound(_ sound: SoundChange) {
    self.sound = sound
    changeSound()
  }

  /// Change the sound, and come back after that.
  func settle(_ sound: SoundChange) async {
    setSound(sound)
    while let changingDelay { await changingDelay.value }
  }

  private func changeSound() {
    guard isOpen, changesSound else { return }
    if sound.equalizer != toldSound.equalizer, player.setEqualizer(sound.equalizer) {
      toldSound.equalizer = sound.equalizer
    }
    guard changingDelay == nil, sound.delay != toldSound.delay else { return }
    changingDelay = Task { [weak self] in
      let delay = await self?.changeDelay()
      self?.changingDelay = nil
      if let self, let delay, delay != sound.delay { changeSound() }
    }
  }

  /// Tell the reader the last delay, and return it.
  private func changeDelay() async -> TimeInterval? {
    // The outputs fill again for this, and a film that plays stands still in the meantime.
    // Under a finger on a slider it has to get on between two changes.
    if player.wantsPlayback { try? await Task.sleep(until: nextDelay) }
    guard !Task.isCancelled else { return nil }
    let delay = sound.delay
    // During a seek this fails, and the end of the seek is the time to try again.
    try? await player.setAudioDelay(delay)
    if player.options.audioDelay == delay {
      toldSound.delay = delay
      nextDelay = .now + .milliseconds(500)
    }
    return delay
  }

  func setSubtitleDelay(_ delay: TimeInterval) { player.subtitleDelay = delay }

  func preview(at time: TimeInterval?) {
    previewing?.cancel()
    guard let time else { return }
    let player = player
    previewing = Task { [weak self] in
      let image = try? await player.scrubPreview(at: time)
      if !Task.isCancelled { self?.report(.preview(image)) }
    }
  }

  /// The older player copies a picture only while it stands still.
  func snapshot() async -> CGImage? {
    guard player.state != .paused else { return await player.snapshot(maximumSize: 4096) }
    if let software = player.software {
      guard let pixels = software.layer.sampleBufferRenderer.displayedPixelBuffer() else {
        return nil
      }
      return await ThumbnailContext.render(CIImage(cvPixelBuffer: pixels), maximumSize: 4096)
    }
    guard let item = player.output.currentItem, !player.isLive else { return nil }
    let generator = AVAssetImageGenerator(asset: item.asset)
    generator.appliesPreferredTrackTransform = true
    generator.requestedTimeToleranceBefore = .zero
    generator.requestedTimeToleranceAfter = .zero
    return try? await generator.image(at: player.output.currentTime()).image
  }

  func statistics() async -> PlaybackStatistics {
    var statistics = PlaybackStatistics()
    let position = position
    statistics.bufferedAhead =
      buffered.first { $0.contains(position) }.map { $0.upperBound - position } ?? 0
    if let measured = await player.statistics() {
      statistics.frames = measured.videoFrames ?? 0
      statistics.droppedFrames = measured.droppedFrames ?? 0
      statistics.stalls = measured.stalls ?? 0
      statistics.bytesReceived = UInt64(clamping: measured.bytesTransferred ?? 0)
    }
    return statistics
  }

  func close() {
    previewing?.cancel()
    changingSubtitles?.cancel()
    changingDelay?.cancel()
    coverSearch?.cancel()
    for task in tasks { task.cancel() }
    system?.close()
    player.close()
    landing.open(.failure(.cancelled))
  }

  func finished() async {
    await coverSearch?.value
    try? await player.shutdown()
  }
}

extension XVPPlayer {
  fileprivate func select(_ track: MediaTrack.ID?, of kind: MediaTrack.Kind) async throws {
    guard kind == .audio, let track, let dash = media?.dash, media?.streamSounds != nil else {
      return try await select(.init(kind), id: track.map { Int32(clamping: $0.index) })
    }
    try await selectDASH(
      videoBitrate: options.videoBitrate, audioLanguage: dash.audioLanguages[track.index])
  }
}

extension XVPMedia {
  /// The sounds of a DASH stream. Only the one that plays is a track of the reader.
  fileprivate var streamSounds: [MediaTrack]? {
    guard let dash, dash.audioLanguages.count > 1 else { return nil }
    return dash.audioLanguages.enumerated().map { index, language in
      var track = MediaTrack(id: .init(kind: .audio, index: index))
      track.language = language
      track.codec = tracks.first { $0.kind == .audio }?.codec ?? ""
      return track
    }
  }

  /// The sound to begin with, unless it plays already. As in the engine, the language counts
  /// first, and then whether the sound describes the picture.
  fileprivate func sound(for options: PlaybackOptions) -> Int32? {
    let sounds = tracks.filter { $0.kind == .audio }
    guard dash == nil, sounds.count > 1 else { return nil }
    func best(_ sounds: [XVPTrack]) -> XVPTrack? {
      guard let language = options.audioLanguage else {
        return sounds.first(where: \.selected) ?? sounds.first
      }
      let offer = sounds.map {
        TrackQuestion.Track(language: $0.language, isDefault: $0.isDefault)
      }
      return TrackQuestion.best(offer: offer, languages: [language], forced: false)
        .answer.map { sounds[$0] }
    }
    var choice = best(sounds)
    if let describes = options.describesPicture {
      let others = sounds.filter { ($0.describesVideo ?? false) == describes }
      // Without a language to go by, or without a sound in it, any other one will do.
      if options.audioLanguage == nil || choice == nil {
        choice = best(others) ?? others.first ?? choice
      } else if let other = best(others), other.language == choice?.language {
        choice = other
      }
    }
    return choice?.selected == true ? nil : choice?.id
  }
}

extension XVPTrack.Kind {
  fileprivate init(_ kind: MediaTrack.Kind) {
    self =
      switch kind {
      case .video: .video
      case .audio: .audio
      case .subtitles: .subtitle
      }
  }
}

extension MediaTrack {
  fileprivate init(_ track: XVPTrack) {
    let kind: Kind =
      switch track.kind {
      case .video: .video
      case .audio: .audio
      case .subtitle: .subtitles
      }
    self.init(id: ID(kind: kind, index: Int(track.id)))
    label = track.title
    language = Self.tag(track.language)
    codec = track.codec
    if track.width > 0, track.height > 0 {
      size = CGSize(width: track.width, height: track.height)
    }
    channels = track.channels > 0 ? track.channels : nil
    describesVideo = track.describesVideo ?? false
    isForced = track.forced
  }
}

extension PlaybackError {
  /// Name an error of the classic players or of the system.
  init(_ error: any Error) {
    switch error {
    case let error as PlaybackError: self = error
    case let error as XVPError:
      let message = error.errorDescription ?? ""
      let reason: Reason =
        switch error {
        case .invalidSource, .seekUnavailable, .audioDelayUnavailable: .invalidSource
        case .timedOut: .timedOut
        case .retryLimitReached: .network
        case .playbackFailed(let code) where (400...599).contains(code): .refused(status: code)
        case .playbackFailed(-2): .network
        case .playbackFailed: .unsupported
        }
      self.init(reason, message)
    case is CancellationError: self = .cancelled
    default:
      self.init(error.isTransportFailure ? .network : .unsupported, error.localizedDescription)
    }
  }
}
