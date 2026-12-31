import AVFoundation
import Network
import XVPBridge

/// Plays one source at a time on Apple's renderers, and lets another one follow without a gap.
///
/// Rust decides what happens. This actor carries it out: it downloads, gives samples to the
/// renderers, sets their clock, and passes on what the application should know. Its
/// executor is a queue on which the renderers ask for more, so a sample reaches them
/// without another hop. Nothing here waits for the main thread.
actor Pipeline {
  /// Something for the main actor, with the number of the source that it is about.
  struct Report: Sendable {
    enum Content: Sendable {
      case news(News)
      /// The stretches of the timeline whose media is here.
      case buffered([Range<Double>])
      /// Pictures look like this from here on.
      case picture(PictureFormat)
      /// The outputs have the first picture, or the first sound, of a new position, or that
      /// is the end.
      case landed(seek: Int)
      /// The media of a position cannot be loaded now.
      case missed(seek: Int)
      /// Where the last step goes. Nil if there is no picture in that direction.
      case stepped(to: Double?)
      /// Whether the source is over soon, so that it is time to prepare the next one.
      case ending(Bool)
      /// The source that was prepared plays now. Its timeline begins here on the clock.
      case tookOver(at: MediaTime)
      /// The source that was prepared is gone. It never played.
      case dropped
    }
    let source: Int
    let content: Content
  }

  private let queue = DispatchSerialQueue(label: "app.xvp.pipeline", qos: .userInteractive)
  nonisolated var unownedExecutor: UnownedSerialExecutor { queue.asUnownedSerialExecutor() }

  /// The clock of the renderers. Reading it is safe from anywhere.
  nonisolated let clock = AVSampleBufferRenderSynchronizer()
  /// Everything that the application should know, in order. It has one listener.
  nonisolated let reports: AsyncStream<Report>
  private let reporter: AsyncStream<Report>.Continuation

  private let outputs: Outputs
  /// What plays, and what follows it.
  private var source: PipelineItem?
  private var next: PipelineItem?
  /// What played until a moment ago. The one that opens now learns from it.
  private var last: PipelineItem?
  /// Where the next source follows on the clock, while the outputs can have samples of both.
  private var border: MediaTime?
  private let alarm: any DispatchSourceTimer
  private var alarmTime = UInt64.max
  /// The system refuses to decode while the application is in the background.
  private var isPictureSuspended = false
  /// What a seek waits for next. Rust may hold it back for a moment if another one was
  /// just before it, so what arrives until its order belongs to the old position.
  private enum Landing { case nothing, order, sample, picture, clock }
  private var landing = Landing.nothing
  /// Whether somebody may see the picture of the last seek.
  private var isSeen = true
  /// The number of the seek that waits.
  private var seekNumber = 0
  private var isDraining = false
  /// A position is reached, and Rust still has something to say about it.
  private var hasLanded = false

  init(screen: Screen) {
    (reports, reporter) = AsyncStream.makeStream()
    outputs = Outputs(screen: screen, clock: clock)
    alarm = DispatchSource.makeTimerSource(flags: .strict, queue: queue)
    // This comes before anything else that the queue will do.
    perform { $0.start() }
  }

  private func start() {
    alarm.setEventHandler { [weak self] in
      self?.assumeIsolated { $0.ring() }
    }
    alarm.activate()
    outputs.observe { [weak self] trouble in
      self?.perform { $0.handle(trouble) }
    } onPicture: { [weak self] place in
      self?.perform { $0.arrive(at: place) }
    }
  }

  deinit {
    alarm.cancel()
    reporter.finish()
  }

  /// Do something here soon. Everything sent this way happens in the order of the calls,
  /// which tasks do not promise.
  nonisolated func perform(_ work: @escaping @Sendable (isolated Pipeline) -> Void) {
    queue.async { self.assumeIsolated(work) }
  }

  // MARK: What the application wants

  /// Replace whatever plays. Reports carry the number from now on.
  func open(
    _ item: CoreSource, number: Int, downloader: any Downloader, preferences: CorePreferences,
    playing: Bool
  ) {
    stop(keepsPicture: true)
    source = begin(item, number, downloader, preferences, after: last)
    last = nil
    play(playing, number)
  }

  /// Get a source ready to follow the one that plays. It does so by itself if both allow it.
  func prepare(
    _ item: CoreSource, number: Int, downloader: any Downloader, preferences: CorePreferences
  ) {
    dropNext()
    next = begin(item, number, downloader, preferences, after: source)
    drain()
  }

  /// Let go of the source that was prepared. If it plays by now it goes on, and the report
  /// about that is on its way.
  func drop(_ number: Int) {
    guard number != source?.number else { return }
    if number == next?.number { dropNext() }
    drain()
    reporter.yield(Report(source: number, content: .dropped))
  }

  /// Play the source that was prepared now, wherever the other one is. The report about that
  /// comes in any case.
  func skip(to number: Int) {
    // It can have taken over by itself a moment ago.
    if number == source?.number { return play(true, number) }
    guard let next, next.number == number else { return }
    part()
    self.next = nil
    stop(keepsPicture: true)
    source = next
    next.forgetSamples()
    next.core.place(at: .zero, follows: false)
    outputs.isFilm = next.isFilm
    outputs.setClock(rate: 0, at: next.still)
    for lane in Lane.allCases { feed(lane) }
    play(true, number)
    report(.tookOver(at: next.offset), of: next)
  }

  private func begin(
    _ item: CoreSource, _ number: Int, _ downloader: any Downloader,
    _ preferences: CorePreferences, after last: PipelineItem?
  ) -> PipelineItem? {
    guard let core = PlayerCore(item, preferences: preferences) else {
      let failure = CoreFailure(code: "source", message: "Not an address.", status: nil)
      reporter.yield(Report(source: number, content: .news(.failed(failure))))
      return nil
    }
    if let last { core.expect(last.core) }
    let source = PipelineItem(number: number, core: core, downloader: downloader)
    guard !item.isNearby else { return source }
    source.network = Task { [weak self] in
      for await path in NWPathMonitor() {
        await self?.setNetwork(isAway: path.status == .unsatisfied, number)
      }
    }
    return source
  }

  private func setNetwork(isAway: Bool, _ number: Int) {
    tell(number) { $0.core.setNetwork(isAway: isAway, $1) }
  }

  func close(_ number: Int, keepsPicture: Bool) {
    if number == next?.number { dropNext() }
    if number == source?.number { stop(keepsPicture: keepsPicture) }
    drain()
  }

  /// Take the last picture off the screen, if nothing plays.
  func clear() {
    if source == nil { outputs.reset(keepsPicture: false) }
  }

  /// Come back after everything that was asked before. If another source follows the one that
  /// closed, it is open by then.
  func settle() { last = nil }

  private func stop(keepsPicture: Bool) {
    part()
    next?.forgetSamples()
    source?.stop()
    last = source ?? last
    source = nil
    landing = .nothing
    hasLanded = false
    outputs.reset(keepsPicture: keepsPicture)
  }

  /// Tell a source what the viewer wants, and do what follows from that. One that is gone
  /// hears nothing.
  private func tell(_ number: Int, _ wish: (PipelineItem, XVPMoment) -> Void) {
    for case let source? in [source, next] where source.number == number {
      wish(source, moment(of: source))
    }
    drain()
  }

  func play(_ wanted: Bool, _ number: Int) {
    tell(number) {
      // One that just opened stands still already.
      if wanted || $0.isPlaying { $0.core.play(wanted, $1) }
      $0.isPlaying = wanted
    }
  }

  func seek(to time: MediaTime, number: Int, isSeen: Bool, of source: Int) {
    guard source == self.source?.number else { return }
    self.isSeen = isSeen
    seekNumber = number
    landing = .order
    tell(source) { $0.core.seek(to: time, $1) }
  }

  /// Go to the next picture or to the one before. It lands even if there is none.
  func step(forward: Bool, number: Int, of source: Int) {
    guard let playing = self.source, playing.number == source else { return }
    isSeen = true
    seekNumber = number
    let step = playing.core.step(forward: forward, moment(of: playing))
    report(.stepped(to: step?.time.seconds), of: playing)
    landing = step?.isReady == false ? .order : .nothing
    drain()
    guard landing == .nothing else { return }
    landing = .clock
    if step != nil { drawStill() }
    land()
  }

  /// Show the picture where the clock stands still. The decoder may need a while for it,
  /// because it begins at a key picture.
  private func drawStill() {
    let drawing = outputs.beginDrawing()
    for delay in [30, 60, 120, 250, 500, 1000] {
      queue.asyncAfter(deadline: .now() + .milliseconds(delay)) { [weak self] in
        self?.assumeIsolated { $0.outputs.drawAgain(drawing) }
      }
    }
    queue.asyncAfter(deadline: .now() + .seconds(2)) { [weak self] in
      self?.assumeIsolated {
        guard $0.outputs.isDrawing else { return }
        $0.outputs.endDrawing(drawing)
        $0.feed(.sound)
      }
    }
  }

  func setRate(_ rate: Double, _ number: Int) {
    tell(number) { $0.core.setRate(rate, $1) }
  }

  func setEqualizer(_ equalizer: XVPEqualizer?, _ number: Int) {
    tell(number) { source, _ in source.core.setEqualizer(equalizer) }
  }

  func setAudioDelay(_ delay: MediaTime, _ number: Int) {
    tell(number) { $0.core.setAudioDelay(delay, $1) }
  }

  func select(_ choice: Int?, for lane: Lane, _ number: Int) {
    tell(number) { $0.core.select(choice, for: lane, $1) }
  }

  /// Refill the picture queue without moving the clock or interrupting the sound.
  func setWindowText(_ text: WindowText?, _ number: Int) {
    guard let source, source.number == number else { return }
    // While playing, apply a change to the next picture without discarding decoded frames.
    let continues = source.captions != nil && text != nil && source.isPlaying && clock.rate > 0
    source.captions = text.map(WindowCaptions.init)
    if !continues { restore(.picture, replacingCaptions: true) }
  }

  func selectSubtitle(_ choice: Int?, delay: MediaTime, _ number: Int) {
    tell(number) { $0.core.selectSubtitle(choice, delay: delay, $1) }
  }

  func selectSecondSubtitle(_ choice: Int?, delay: MediaTime, _ number: Int) {
    tell(number) { $0.core.selectSecondSubtitle(choice, delay: delay, $1) }
  }

  func second(_ ad: UInt32, _ event: SecondEvent, _ number: Int) {
    tell(number) { $0.core.second(ad, event, $1) }
  }

  func skipBreak(_ number: Int) {
    tell(number) { $0.core.skipBreak($1) }
  }

  func preview(at time: MediaTime?, _ number: Int) {
    tell(number) { $0.core.preview(at: time, $1) }
  }

  func saveMemory(_ isScarce: Bool, _ number: Int) {
    tell(number) { $0.core.saveMemory(isScarce, $1) }
  }

  func prefer(_ preferences: CorePreferences, _ number: Int) {
    tell(number) { $0.core.prefer(preferences, $1) }
  }

  func setVolume(_ volume: Float, isMuted: Bool) {
    outputs.setVolume(volume, isMuted: isMuted)
  }

  #if os(macOS)
    var soundDevice: String? { outputs.soundDevice }

    /// Play the sound on the device with this name. Nil is the default of the system.
    func setAudioOutput(_ device: String?) {
      if outputs.setDevice(device) { restore(.sound) }
    }
  #endif

  /// Stop decoding pictures, or go on at the position where the sound is by now.
  func suspendPicture(_ isSuspended: Bool) {
    guard isPictureSuspended != isSuspended else { return }
    isPictureSuspended = isSuspended
    guard isSuspended else { return restore(.picture) }
    outputs.stopAsking(.picture)
    // No picture comes for a seek that is on its way.
    if landing == .sample || landing == .picture, source?.hasPicture == true {
      landing = .clock
      land()
    }
  }

  // MARK: What the network says

  private func hear(_ progress: Progressed, from id: UInt32, of number: Int) {
    tell(number) { source, moment in
      guard source.downloads[id] != nil else { return }
      source.checkBufferSoon()
      switch progress {
      case .responded(let answer): source.core.responded(id, answer, moment)
      case .received(let data):
        for region in data.regions {
          region.withUnsafeBytes { source.core.received(id, $0, moment) }
        }
      case .finished:
        source.downloads[id] = nil
        source.core.finished(id, moment)
      case .broke(let cause, let text):
        source.downloads[id] = nil
        if cause == .refused { source.refusal = text }
        source.core.broke(id, cause, moment)
      }
    }
  }

  // MARK: What the outputs say

  private func handle(_ trouble: Outputs.Trouble) {
    switch trouble {
    case .lost(let lane): restore(lane)
    case .refused(let lane, let flushed):
      guard !outputs.isGone(lane, flushed: flushed) else { return }
      if let next, next.lanes.contains(lane) {
        // The outputs do not go from one to the other. They begin anew with the next one.
        next.mayFollow = false
        part()
      } else if let source {
        outputs.flush(lane)
        source.core.refused(lane, moment(of: source))
      }
      drain()
    }
  }

  /// Fill an output again after it dropped what it had.
  func restore(_ lane: Lane, replacingCaptions: Bool = false) {
    guard lane == .sound || !isPictureSuspended else { return }
    outputs.flush(lane, replacingCaptions: replacingCaptions)
    if let source { source.core.lost(lane, moment(of: source)) }
    loseNext(lane)
    drain()
  }

  // MARK: What comes next

  /// Put the next source right behind this one, once both are ready for that.
  private func join() {
    guard border == nil, landing == .nothing, let source, let next, next.mayFollow,
      let entrance = next.core.entrance, let exit = source.core.exit
    else { return }
    border = exit
    source.core.lead(true)
    next.offset = exit - entrance
    next.still = exit
    next.core.place(at: next.offset, follows: true)
    for lane in Lane.allCases { feed(lane) }
  }

  /// The next source follows nowhere for now. Its samples can still be in the outputs.
  private func part() {
    guard border != nil, let next else { return }
    border = nil
    source?.core.lead(false)
    next.still = next.still - next.offset
    next.offset = .zero
    next.core.place(at: .zero, follows: true)
  }

  /// An output has nothing of the next source any more.
  private func loseNext(_ lane: Lane) {
    part()
    guard let next, next.lanes.remove(lane) != nil else { return }
    if lane == .picture { next.frames = 0 }
    next.core.lost(lane, moment(of: next))
  }

  /// Without a border, samples of the next source are in the way of those of this one. False
  /// if there are none.
  @discardableResult private func takeBack() -> Bool {
    guard border == nil, let next, let source, !next.lanes.isEmpty else { return false }
    for lane in next.lanes {
      outputs.flush(lane)
      source.core.lost(lane, moment(of: source))
      loseNext(lane)
    }
    return true
  }

  private func dropNext() {
    part()
    takeBack()
    next?.stop()
    next = nil
  }

  /// Once the clock is past the border, the next source is the one that plays.
  private func cross() {
    guard let border, let next, let last = source, landing == .nothing, outputs.hasArrived,
      outputs.position >= border
    else { return }
    self.border = nil
    self.next = nil
    source = next
    next.lanes = []
    next.core.place(at: next.offset, follows: false)
    outputs.isFilm = next.isFilm
    last.stop()
    awaitPicture()
    // Whoever hears of the change finds the status that belongs to it.
    play(last.isPlaying, next.number)
    report(.tookOver(at: next.offset), of: next)
  }

  // MARK: What Rust wants

  /// A source that is not on yet has a clock that stands still.
  private func moment(of source: PipelineItem) -> XVPMoment {
    let position = source === next ? source.still : outputs.position
    return XVPMoment(now: PlayerCore.now(), position: position.units)
  }

  private func nextOrder() -> (Order, PipelineItem)? {
    for case let source? in [source, next] {
      if let order = source.core.nextOrder() { return (order, source) }
    }
    return nil
  }

  private func drain() {
    isDraining = true
    repeat {
      while let (order, source) = nextOrder() { carryOut(order, of: source) }
    } while takeBack()
    // The system does not tell of a picture that nobody sees while the clock runs. Media is here
    // by then, but the decoder can still be on its way to the picture. The clock also moves a
    // little to draw a still picture, and that one is worth the wait.
    if landing == .sample || landing == .picture, !isSeen, clock.rate > 0, !outputs.isDrawing {
      landing = .clock
      land()
    }
    // The sound of a film can go on after its last picture, and none comes for a seek there.
    if landing == .sample, let source, source.hasPicture, source.core.isThrough(with: .picture) {
      landing = .clock
      land()
    }
    isDraining = false
    if hasLanded { tellLanding() }
    if landing == .nothing, let source, source.needsCaptions {
      source.needsCaptions = false
      if !source.isPlaying, source.captions != nil {
        return restore(.picture, replacingCaptions: true)
      }
    }
    for case let source? in [source, next] {
      if let buffered = source.checkBuffer() { report(.buffered(buffered), of: source) }
    }
    if let source, source.isEnding != source.core.isEnding {
      source.isEnding.toggle()
      report(.ending(source.isEnding), of: source)
    }
    join()
    cross()
    if outputs.needsSound { feed(.sound) }
    outputs.checkStart()
    let times = [source, next].compactMap(\.self).flatMap { [$0.core.deadline, $0.bufferCheck] }
    let checks = [arrival, outputs.soundCheck, outputs.startCheck]
    setAlarm((times + checks).compactMap(\.self).min() ?? .max)
  }

  /// When the clock is at the border.
  private var arrival: UInt64? {
    guard let border, clock.rate > 0 else { return nil }
    let seconds = max(0, (border - outputs.position).seconds / Double(clock.rate))
    // A moment too early is another round.
    return PlayerCore.now() + UInt64(seconds * 1e9) + 500_000
  }

  private func carryOut(_ order: Order, of source: PipelineItem) {
    switch order {
    case .fetch(let fetch): start(fetch, for: source)
    case .cancel(let id): source.downloads.removeValue(forKey: id)?.cancel()
    case .supply(let lane):
      // Also in the background, where nobody decodes them.
      if lane == .picture { source.isFilm = true }
      if source === self.source { outputs.isFilm = source.isFilm }
      if source === self.source || border != nil { feed(lane) }
    case .flush(let lane):
      source.checkBufferSoon()
      if source === self.source {
        outputs.flush(lane)
        loseNext(lane)
      } else if source.lanes.contains(lane) {
        part()
      }
    case .clock(let rate, let time):
      guard source === self.source else {
        source.still = time ?? source.still
        return
      }
      // The sound waited for the end of the drawing. A clock that runs already would stop for
      // a new output.
      if rate > 0, outputs.isDrawing { feed(.sound, isStarting: true) }
      outputs.setClock(rate: rate, at: time)
      guard landing == .order, time != nil else { return }
      landing = isPictureSuspended && source.hasPicture ? .clock : .sample
      land()
    case .tell(.lost):
      guard source === self.source, landing != .nothing else { return }
      landing = .nothing
      report(.missed(seek: seekNumber), of: source)
    case .tell(.failed(let failure)) where failure.code == "refused":
      // Rust only knows that the request was refused.
      let message = source.refusal ?? failure.message
      let known = CoreFailure(code: failure.code, message: message, status: failure.status)
      report(.news(.failed(known)), of: source)
    case .tell(let news):
      if case .timeline = news { source.checkBufferSoon() }
      // An embedded track can arrive after the still picture of a seek.
      if source === self.source, !source.isPlaying, let captions = source.captions,
        captions.isMissing(news)
      {
        source.needsCaptions = true
      }
      report(.news(news), of: source)
      // Nothing comes after the end, so a seek to it has nothing to wait for.
      if case .status(.ended) = news { tellLanding() }
    }
  }

  private func start(_ fetch: Fetch, for source: PipelineItem) {
    let number = source.number
    source.downloads[fetch.id] = source.downloader.start(fetch) { [weak self] progress in
      self?.perform { $0.hear(progress, from: fetch.id, of: number) }
    }
  }

  /// Give an output as much as it takes. It asks again once it has room.
  private func feed(_ lane: Lane, isStarting: Bool = false) {
    if lane == .picture, isPictureSuspended { return }
    if lane == .sound, outputs.isDrawing, !isStarting { return outputs.stopAsking(lane) }
    defer { if outputs.needsDrawing { drawStill() } }
    while outputs.wantsMore(lane) {
      guard let (sample, source) = nextSample(for: lane) else {
        outputs.stopAsking(lane)
        return
      }
      outputs.enqueue(sample, to: lane)
      if lane == .picture { notice(sample, of: source) }
      if landing == .sample, sample.isShown {
        if lane == .picture {
          landing = .picture
          awaitPicture()
        } else if !source.hasPicture {
          landing = .clock
          land()
        }
      }
    }
    outputs.ask(lane, on: queue) { [weak self] in
      self?.assumeIsolated {
        $0.feed(lane)
        // A turned picture can wait for room on the screen, which nobody else would notice.
        $0.drain()
      }
    }
  }

  /// The samples of the next source come when this one has no more.
  private func nextSample(for lane: Lane) -> (CMSampleBuffer, PipelineItem)? {
    guard let source else { return nil }
    if let sample = source.core.nextSample(for: lane, captions: source.captions) {
      return (sample, source)
    }
    guard border != nil, source.core.isThrough(with: lane), source.core.exit != nil, let next,
      let sample = next.core.nextSample(for: lane)
    else { return nil }
    next.lanes.insert(lane)
    return (sample, next)
  }

  /// The system says when the picture is there. If it does not, the clock has to do.
  private func awaitPicture() {
    let place = outputs.place
    queue.asyncAfter(deadline: .now() + .milliseconds(700)) { [weak self] in
      self?.assumeIsolated { $0.arrive(at: place) }
    }
  }

  /// The picture of a place goes to the screen.
  private func arrive(at place: Int) {
    guard place == outputs.place, let source else { return }
    if landing == .picture {
      landing = .clock
      land()
    } else if landing == .order || landing == .nothing {
      // Somebody who drags along the timeline is ahead of this picture, and nobody waits for
      // the first one of a source.
      source.core.landed(moment(of: source))
      drain()
    }
  }

  private func land() {
    guard landing == .clock else { return }
    if outputs.hasArrived {
      landing = .nothing
      // Whoever waits for this finds the status that belongs to it.
      if isDraining { hasLanded = true } else { tellLanding() }
    } else {
      queue.asyncAfter(deadline: .now() + .milliseconds(5)) { [weak self] in
        self?.assumeIsolated { $0.land() }
      }
    }
  }

  private func tellLanding() {
    hasLanded = false
    guard let source else { return }
    report(.landed(seek: seekNumber), of: source)
    source.core.landed(moment(of: source))
    drain()
  }

  private func notice(_ picture: CMSampleBuffer, of source: PipelineItem) {
    if let format = source.notice(picture) { report(.picture(format), of: source) }
  }

  private func ring() {
    alarmTime = .max
    for case let source? in [source, next] { source.core.tick(moment(of: source)) }
    drain()
  }

  private func setAlarm(_ time: UInt64) {
    guard time != alarmTime else { return }
    alarmTime = time
    guard time != .max else {
      alarm.schedule(deadline: .distantFuture)
      return
    }
    let now = PlayerCore.now()
    let wait = time > now ? min(time - now, 3_600_000_000_000) : 0
    alarm.schedule(deadline: .now() + .nanoseconds(Int(wait)), leeway: .milliseconds(2))
  }

  // MARK: What the application learns

  private func report(_ content: Report.Content, of source: PipelineItem) {
    reporter.yield(Report(source: source.number, content: content))
  }

  /// How things are going right now. Nil once the source is gone.
  func health(of number: Int) -> (core: CoreHealth, frames: Int)? {
    let item = [source, next].compactMap(\.self).first { $0.number == number }
    return item.map { ($0.core.health, $0.frames) }
  }
}

/// A source with all that belongs to it until it is over. Only the pipeline uses it.
private final class PipelineItem {
  let number: Int
  let core: PlayerCore
  var captions: WindowCaptions?
  var needsCaptions = false
  let downloader: any Downloader
  var downloads: [UInt32: any Download] = [:]
  /// Why the last request was refused, if it was not the address.
  var refusal: String?
  /// Tells whether the device has a network, while the source needs one.
  var network: Task<Void, Never>?
  /// Whether the viewer wants it to play.
  var isPlaying = false
  var isEnding = false
  /// Whether there are pictures to the sound.
  var isFilm = false
  /// Whether a position is reached with a picture. Without one, sound has to do.
  private(set) var hasPicture = false
  /// The pictures that the outputs got. The layer only counts those of all sources together,
  /// and some time after it got them.
  var frames = 0
  private var pictureFormat: PictureFormat?
  private var buffered: [Range<Double>] = []
  /// When to look at the buffer again, and when that last happened.
  private(set) var bufferCheck: UInt64?
  private var lastBufferCheck: UInt64 = 0

  // While it waits for its turn:

  /// Whether the outputs could go on with it.
  var mayFollow = true
  /// Where its timeline begins on the clock, and where that stands for it.
  var offset = MediaTime.zero
  var still = MediaTime.zero
  /// The outputs that have samples of it already.
  var lanes: Set<Lane> = []

  init(number: Int, core: consuming PlayerCore, downloader: any Downloader) {
    self.number = number
    self.core = core
    self.downloader = downloader
  }

  deinit { stop() }

  func stop() {
    for download in downloads.values { download.cancel() }
    downloads.removeAll()
    network?.cancel()
  }

  /// The outputs are empty.
  func forgetSamples() {
    for lane in lanes {
      core.lost(lane, XVPMoment(now: PlayerCore.now(), position: still.units))
    }
    lanes = []
    frames = 0
  }

  /// It grows with every packet from the network, which is more often than anybody looks.
  func checkBufferSoon() {
    bufferCheck = bufferCheck ?? lastBufferCheck + 200_000_000
  }

  /// What is here, if it is time to look and something changed.
  func checkBuffer() -> [Range<Double>]? {
    guard let bufferCheck, bufferCheck <= PlayerCore.now() else { return nil }
    self.bufferCheck = nil
    lastBufferCheck = PlayerCore.now()
    let buffered = core.buffered
    guard buffered != self.buffered else { return nil }
    self.buffered = buffered
    return buffered
  }

  /// How pictures look from here on, if that is new.
  func notice(_ picture: CMSampleBuffer) -> PictureFormat? {
    hasPicture = true
    if picture.isShown { frames += 1 }
    guard let description = picture.formatDescription,
      pictureFormat?.description !== description || pictureFormat?.frameRate == nil
    else { return nil }
    let format = PictureFormat(description: description, duration: picture.duration)
    guard pictureFormat != format else { return nil }
    pictureFormat = format
    return format
  }
}

/// How the pictures look that go to the screen.
struct PictureFormat: Sendable, Equatable {
  let description: CMFormatDescription
  /// Pictures per second, if they say how long they last.
  let frameRate: Double?

  init(description: CMFormatDescription, duration: CMTime) {
    self.description = description
    let seconds = duration.isNumeric ? duration.seconds : 0
    frameRate = seconds > 0 ? 1 / seconds : nil
  }

  /// The size at which a viewer sees them, with pixels of another shape made square.
  var size: CGSize {
    description.presentationDimensions(
      usePixelAspectRatio: true, useCleanAperture: true)
  }
}
