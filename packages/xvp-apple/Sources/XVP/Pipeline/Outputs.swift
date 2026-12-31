import AVFoundation
import Synchronization

/// The layer that shows pictures, and the renderer behind it.
///
/// Apple documents that a renderer can be used away from the main thread. The type is only
/// marked as not sendable because two threads must not use it at once. The pipeline is the
/// only one to use it after this.
struct Screen: @unchecked Sendable {
  let renderer: AVSampleBufferVideoRenderer

  @MainActor init(_ layer: AVSampleBufferDisplayLayer) { renderer = layer.sampleBufferRenderer }
}

/// Apple's renderers and the clock that they follow. Only the pipeline uses it.
final class Outputs {
  #if os(macOS)
    // Quick Look cannot create an audio renderer. Adding one to the clock raises an exception.
    static let inQuickLook = isFilePreview(
      Bundle.main.object(forInfoDictionaryKey: "NSExtension") as? [String: Any])

    static func isFilePreview(_ info: [String: Any]?) -> Bool {
      info?["NSExtensionPointIdentifier"] as? String == "com.apple.quicklook.preview"
    }
  #endif

  enum Trouble: Sendable {
    /// The system made an output drop what it had.
    case lost(Lane)
    /// An output cannot decode what it got, and was done with so many flushes by then.
    case refused(Lane, flushed: Int)
  }

  private let clock: AVSampleBufferRenderSynchronizer
  private let pictures: AVSampleBufferVideoRenderer
  private var sounds: AVSampleBufferAudioRenderer?
  private var asking: Set<Lane> = []
  private var volume: Float = 1
  private var isMuted = false
  private var observers: [any NSObjectProtocol] = []
  private var soundObservers: [any NSObjectProtocol] = []
  private var soundFailure: NSKeyValueObservation?
  /// How many renderers failed for this source.
  private var soundFailures = 0
  private var onTrouble: @Sendable (Trouble) -> Void = { _ in }
  /// How many flushes of the pictures began, and how many the system is done with.
  private var flushes = 0
  private let flushed = Counter()

  private final class Counter: Sendable { let value = Atomic(0) }

  private var onPicture: @Sendable (_ place: Int) -> Void = { _ in }

  /// How often the clock was sent to another place.
  private(set) var place = 0
  private var goal = CMTime.zero
  /// When the picture for this place begins, among those that the output has. It tells when
  /// the system takes it.
  private var best: (time: CMTime, mark: PictureMark)?
  /// Times in files are rounded, so a picture can begin this much after its place.
  private static let rounding = CMTime(value: 1, timescale: 1_000)

  init(screen: Screen, clock: AVSampleBufferRenderSynchronizer) {
    self.clock = clock
    pictures = screen.renderer
    // Rust starts the clock once enough media is here. A renderer without media, as in a
    // film whose sound ends early, must not hold it.
    clock.delaysRateChangeUntilHasSufficientMediaData = false
    clock.addRenderer(pictures)
  }

  deinit {
    let center = NotificationCenter.default
    for observer in observers + soundObservers { center.removeObserver(observer) }
    pictures.stopRequestingMediaData()
    sounds?.stopRequestingMediaData()
  }

  /// `onPicture` gets the number of a place when its picture goes to the screen.
  func observe(
    _ report: @escaping @Sendable (Trouble) -> Void,
    onPicture: @escaping @Sendable (_ place: Int) -> Void
  ) {
    onTrouble = report
    self.onPicture = onPicture
    let center = NotificationCenter.default
    observers = [
      center.addObserver(
        forName: AVSampleBufferVideoRenderer.didFailToDecodeNotification, object: pictures,
        queue: nil
      ) { [flushed] _ in
        report(.refused(.picture, flushed: flushed.value.load(ordering: .relaxed)))
      },
      center.addObserver(
        forName: AVSampleBufferVideoRenderer.requiresFlushToResumeDecodingDidChangeNotification,
        object: pictures, queue: nil
      ) { note in
        let renderer = note.object as? AVSampleBufferVideoRenderer
        if renderer?.requiresFlushToResumeDecoding == true { report(.lost(.picture)) }
      },
    ]
  }

  /// Whether an output refused something that is not in it any more. It speaks of each
  /// picture by itself, and goes on for some milliseconds after a flush began.
  func isGone(_ lane: Lane, flushed: Int) -> Bool { lane == .picture && flushed < flushes }

  private func flushPictures(keepsLast: Bool) {
    flushes += 1
    pictures.flush(removingDisplayedImage: !keepsLast) { [flushed] in
      flushed.value.add(1, ordering: .relaxed)
    }
  }

  // MARK: The clock

  var position: MediaTime { MediaTime(clock.currentTime()) ?? .zero }

  /// Where the clock was sent, and when. It can read its old time for a moment after that.
  private var destination: (time: MediaTime, since: ContinuousClock.Instant)?
  /// Where the clock stands still since it was moved.
  private var still: MediaTime?
  /// Whether the output got a picture for that place that does not show itself.
  private(set) var needsDrawing = false
  /// Whether time passes for a picture. Give it no sound meanwhile: to drop that again for
  /// another place takes up to a tenth of a second then, because the audio hardware runs.
  private(set) var isDrawing = false
  private var drawing = 0

  /// Whether the clock reads the time that it was sent to, or later.
  var hasArrived: Bool {
    guard let destination else { return true }
    let elapsed = (ContinuousClock.now - destination.since) / .seconds(1)
    let distance = position.time.seconds - destination.time.time.seconds
    let isThere = distance > -0.02 && distance < elapsed * Double(clock.rate) + 0.3
    // After a second it is where it is.
    guard isThere || elapsed > 1 else { return false }
    self.destination = nil
    return true
  }

  func setClock(rate: Double, at time: MediaTime?) {
    // A clock that starts waits for the audio hardware, and without a sound to play that can
    // be forever. The renderer can be left from the film before.
    if rate > 0, still != nil || clock.rate == 0,
      soundEnd.map({ $0 <= (time ?? position).time }) ?? true
    {
      detachSound()
    }
    if rate == 0 {
      startCheck = nil
    } else if time != nil || speed == 0 {
      startCheck = PlayerCore.now() + Self.patience
      startDelay = 2 * Self.patience
    }
    stopDrawing()
    if let time {
      destination = (time, .now)
      place += 1
      goal = time.time
      best = nil
      still = rate == 0 ? time : nil
      clock.setRate(Float(rate), time: time.time)
    } else if speed != Float(rate) || clock.rate != Float(rate) {
      // The audio clock can report zero while a nonzero rate change is pending.
      clock.rate = Float(rate)
    }
    speed = Float(rate)
  }

  /// How fast the clock was told to run.
  private var speed: Float = 0
  /// When to see whether it does so since it started, and how long to wait after that.
  private(set) var startCheck: UInt64?
  private var startDelay: UInt64 = 0
  private static let patience: UInt64 = 500_000_000

  /// Start a clock again that never began to run.
  ///
  /// One that is stopped and started twice in a row waits for the audio hardware forever, about
  /// once in a hundred times. Setting its time as well helps. Speakers on the network can need
  /// long as well, so it gets more time after each try.
  func checkStart() {
    guard let startCheck, startCheck <= PlayerCore.now() else { return }
    guard clock.timebase.rate == 0 else {
      self.startCheck = nil
      return
    }
    clock.setRate(speed, time: clock.currentTime())
    self.startCheck = PlayerCore.now() + startDelay
    startDelay *= 2
  }

  /// Show the picture where a clock stands still.
  ///
  /// A layer draws only while time passes. So a clock that was moved does not always show
  /// another picture, and neither does a picture that arrives later, unless Rust marked it
  /// to be shown at once. That is not possible if the decoder needs a later picture first.
  ///
  /// This lets a sliver of time pass, without a sound. Do it again with ``drawAgain(_:)`` while the decoder may
  /// still be busy, and call ``endDrawing(_:)`` after that.
  func beginDrawing() -> Int {
    needsDrawing = false
    isDrawing = true
    drawing += 1
    sounds?.isMuted = true
    passSliver()
    return drawing
  }

  func drawAgain(_ number: Int) {
    if number == drawing, isDrawing { passSliver() }
  }

  func endDrawing(_ number: Int) {
    guard number == drawing else { return }
    finishDrawing()
  }

  private func finishDrawing() {
    guard isDrawing, let still else { return }
    clock.setRate(0, time: still.time)
    stopDrawing()
    self.still = still
  }

  private func passSliver() {
    guard let still else { return }
    var time = still.time
    if let best, best.time <= time + Self.rounding { time = max(time, best.time) }
    // With sound, a clock that begins to run waits for the audio hardware first. One that
    // stands still moves at once.
    clock.setRate(0, time: time)
    clock.setRate(0.0001, time: time)
  }

  /// Have the system tell when it takes this picture, if it is the one for the last place.
  /// That is the last one that begins until then, or else the first one after it. The decoder
  /// can need others before it.
  private func follow(_ picture: CMSampleBuffer) {
    guard picture.isShown else { return }
    let time = picture.presentationTimeStamp
    if let best {
      let isBetter = time <= goal ? best.time < time || best.time > goal : time < best.time
      guard isBetter else { return }
    }
    best = (time, PictureMark(picture) { [onPicture, place] in onPicture(place) })
  }

  /// See whether a clock that stands still has to move for this picture.
  private func expect(_ picture: CMSampleBuffer) {
    guard let still, picture.isShown else { return }
    if picture.showsAtOnce {
      finishDrawing()
      needsDrawing = false
    } else if picture.presentationTimeStamp <= still.time + Self.rounding {
      needsDrawing = true
    }
  }

  private func stopDrawing() {
    still = nil
    needsDrawing = false
    guard isDrawing else { return }
    isDrawing = false
    sounds?.isMuted = isMuted
  }

  // MARK: The samples

  #if DEBUG
    /// Let tests hear and see what the system gets, and on which clock. Several run at a time.
    typealias Observers = [UUID:
      @Sendable (CMSampleBuffer, AVSampleBufferRenderSynchronizer) -> Void]
    static let soundObservers = Mutex<Observers>([:])
    static let pictureObservers = Mutex<Observers>([:])
  #endif

  func wantsMore(_ lane: Lane) -> Bool {
    switch lane {
    case .picture: pictures.isReadyForMoreMediaData
    case .sound: sounds?.isReadyForMoreMediaData ?? true || soundLeft < 1.5
    }
  }

  /// Where the sound ends that the output has.
  private var soundEnd: CMTime?

  /// For how many seconds the output has sound, or endless while nobody needs any.
  private var soundLeft: Double {
    guard let soundEnd, clock.rate > 0 else { return .infinity }
    let left = (soundEnd - clock.currentTime()).seconds / Double(clock.rate)
    // The clock can be somewhere else for a moment after a seek.
    return left > 0 ? left : .infinity
  }

  /// Whether to give it more now. The output asks by itself, but only every half second,
  /// and often at the last moment. If the pipeline is busy then, everybody hears it.
  var needsSound: Bool { soundLeft <= 1 }

  /// When it will need more.
  var soundCheck: UInt64? {
    let left = soundLeft
    return left.isFinite && left > 1 ? PlayerCore.now() + UInt64((left - 1) * 1e9) : nil
  }

  func enqueue(_ sample: CMSampleBuffer, to lane: Lane) {
    switch lane {
    case .picture:
      expect(sample)
      follow(sample)
      pictures.enqueue(sample)
      #if DEBUG
        for see in Self.pictureObservers.withLock({ Array($0.values) }) { see(sample, clock) }
      #endif
    case .sound:
      #if os(macOS)
        if Self.inQuickLook { return }
      #endif
      (sounds ?? attachSound()).enqueue(sample)
      soundEnd = sample.outputPresentationTimeStamp + sample.outputDuration
      #if DEBUG
        for hear in Self.soundObservers.withLock({ Array($0.values) }) { hear(sample, clock) }
      #endif
    }
  }

  /// Call this each time an output has room, until it gets no more.
  func ask(_ lane: Lane, on queue: DispatchQueue, _ more: @escaping @Sendable () -> Void) {
    guard asking.insert(lane).inserted else { return }
    switch lane {
    case .picture: pictures.requestMediaDataWhenReady(on: queue, using: more)
    case .sound: sounds?.requestMediaDataWhenReady(on: queue, using: more)
    }
  }

  func stopAsking(_ lane: Lane) {
    guard asking.remove(lane) != nil else { return }
    switch lane {
    case .picture: pictures.stopRequestingMediaData()
    case .sound: sounds?.stopRequestingMediaData()
    }
  }

  /// Drop what is not shown yet. A paused layer can ignore a replacement with
  /// new captions at the same time if it keeps the old picture.
  func flush(_ lane: Lane, replacingCaptions: Bool = false) {
    stopAsking(lane)
    switch lane {
    case .picture:
      needsDrawing = false
      best = nil
      flushPictures(keepsLast: !replacingCaptions || speed != 0)
    case .sound:
      let hadSound = soundEnd != nil
      soundEnd = nil
      // A renderer that failed never plays again. The next sample makes another one.
      if sounds?.status == .failed {
        soundFailures += 1
        detachSound()
      } else if hadSound {
        sounds?.flush()
      }
    }
  }

  func reset(keepsPicture: Bool) {
    clock.rate = 0
    speed = 0
    startCheck = nil
    stopAsking(.picture)
    // No picture from before counts for the next source.
    place += 1
    flushPictures(keepsLast: keepsPicture)
    detachSound()
    isFilm = false
    soundFailures = 0
  }

  func setVolume(_ volume: Float, isMuted: Bool) {
    self.volume = volume
    self.isMuted = isMuted
    sounds?.volume = volume
    sounds?.isMuted = isMuted
  }

  #if os(macOS)
    /// The device for the sound, or nil for the default of the system.
    private var device: String?
    /// The device that has the sound now, nil for the default or without sound.
    var soundDevice: String? { sounds?.audioOutputDeviceUniqueID }

    /// True if the output lost the sound that it had, and needs it again.
    func setDevice(_ device: String?) -> Bool {
      guard device != self.device else { return false }
      self.device = device
      guard let sounds else { return false }
      if let device {
        sounds.audioOutputDeviceUniqueID = device
        return false
      }
      // A renderer that had a device raises an exception for nil. The next sample makes one
      // that follows the system.
      detachSound()
      return true
    }
  #endif

  /// Whether there are pictures to the sound.
  var isFilm = false {
    didSet { if isFilm != oldValue { sounds?.isForFilm = isFilm } }
  }

  /// A film without sound gets no renderer for it, because one keeps the audio hardware
  /// awake.
  private func attachSound() -> AVSampleBufferAudioRenderer {
    let renderer = AVSampleBufferAudioRenderer()
    renderer.volume = volume
    renderer.isMuted = isMuted
    renderer.audioTimePitchAlgorithm = .timeDomain
    renderer.isForFilm = isFilm
    #if os(macOS)
      if let device { renderer.audioOutputDeviceUniqueID = device }
    #endif
    clock.addRenderer(renderer)
    sounds = renderer
    let center = NotificationCenter.default
    let report = onTrouble
    soundObservers = [
      center.addObserver(
        forName: .AVSampleBufferAudioRendererWasFlushedAutomatically, object: renderer, queue: nil
      ) { _ in report(.lost(.sound)) }
    ]
    // Nothing else says that it plays no more. If every new one fails, the film goes on
    // without sound.
    if soundFailures < 3 {
      soundFailure = renderer.observe(\.status) { renderer, _ in
        if renderer.status == .failed { report(.lost(.sound)) }
      }
    }
    return renderer
  }

  private func detachSound() {
    stopAsking(.sound)
    for observer in soundObservers { NotificationCenter.default.removeObserver(observer) }
    soundObservers = []
    soundFailure = nil
    soundEnd = nil
    guard let sounds else { return }
    sounds.flush()
    clock.removeRenderer(sounds, at: .invalid)
    self.sounds = nil
  }
}

extension CMSampleBuffer {
  /// False for one that only prepares the decoder.
  var isShown: Bool { !hasMark(.doNotDisplay) }

  /// Whether it goes on the screen once it is decoded, whatever the clock says.
  fileprivate var showsAtOnce: Bool { hasMark(.displayImmediately) }

  private func hasMark(_ mark: CMSampleBuffer.PerSampleAttachmentsDictionary.Key) -> Bool {
    sampleAttachments.first?[mark] as? Bool == true
  }
}

extension AVSampleBufferAudioRenderer {
  /// Headphones that can place sound in the room do it with every sound of a film, as they do
  /// for AVPlayer. Music needs more than two channels for that.
  var isForFilm: Bool {
    get { allowedAudioSpatializationFormats == .monoStereoAndMultichannel }
    set {
      allowedAudioSpatializationFormats = newValue ? .monoStereoAndMultichannel : .multichannel
    }
  }
}
