import AVFoundation
import XVPBridge

#if os(macOS)
  import AppKit
#endif
#if os(macOS) || os(tvOS)
  import IOSurface
#elseif os(iOS)
  import UIKit
#endif

/// Rust owns the blocking decoder. This adapter only transfers completed
/// buffers into Apple's synchronized renderers and observes their media clock.
@MainActor
final class SoftwareOutput {
  #if DEBUG
    // The opt-in matrix inspects submitted samples without retaining them.
    static var observeSubmission: ((SoftwareOutput, CMSampleBuffer) -> Void)?
  #endif
  let layer = AVSampleBufferDisplayLayer()
  weak var pictureOutput: XVPPictureOutput?
  #if os(tvOS)
    let displayProfile = TVDisplayProfile()
  #endif
  private(set) var audio: AVSampleBufferAudioRenderer?
  #if os(macOS)
    private(set) var defaultAudioWatch: MacAudioWatch?
    private var audioDeviceUID: String?

    func pinAudioOutput(_ uid: String) {
      defaultAudioWatch = nil
      audioDeviceUID = uid
      if let audio, audio.audioOutputDeviceUniqueID != uid {
        audio.audioOutputDeviceUniqueID = uid
      }
    }

    @available(macOS 15, *)
    func restoreDefaultAudioOutput() throws {
      guard audioDeviceUID != nil else { return }
      if let audio { defaultAudioWatch = try MacAudioWatch.followDefault(audio) }
      audioDeviceUID = nil
    }
  #endif
  var volume: Float = 1 { didSet { audio?.volume = volume } }
  var isMuted = false { didSet { audio?.isMuted = isMuted } }
  private let clock = AVSampleBufferRenderSynchronizer()
  private(set) var worker: UInt64 = 0
  weak var bearer: BearerSession?
  private var preparation: ReaderPreparation?
  private var pending: CMSampleBuffer?
  // Some files store their sound far ahead of the picture, such as those that
  // Apple's exporters write. This sound waits here, or it would block the
  // pictures behind it that are due now.
  private var early: [(sound: CMSampleBuffer, timestamp: Double)] = []
  /// Whether the first picture is still behind such sound.
  var awaitsPicture: Bool { !early.isEmpty && videoFrames == 0 }
  // The renderer's readiness flag is advisory for live input. Weak
  // references account for extra surfaces without retaining them. A seek,
  // a ready signal or a clock tick does not prove that a surface is free.
  private struct Extra {
    weak var pixels: CVPixelBuffer?
  }
  private var extra: [Extra] = []
  private var allowsReserve = false
  var prefersLiveDASHReserve = false
  var reservedSurfaces: Int {
    let liveCount = extra.count { $0.pixels != nil }
    #if os(macOS) || os(tvOS)
      return liveCount + reserve.outstanding
    #else
      return liveCount
    #endif
  }

  private func admitLive(_ pixels: CVPixelBuffer, duration: Double, lead: Double) -> Bool {
    var size = CVPixelBufferGetDataSize(pixels)
    #if os(macOS) || os(tvOS)
      if let surface = CVPixelBufferGetIOSurface(pixels)?.takeUnretainedValue() {
        size = max(size, IOSurfaceGetAllocSize(surface))
      }
    #endif
    guard let bytes = UInt64(exactly: size) else { return false }
    extra.removeAll { $0.pixels == nil }
    let limit = xvp_apple_v1_live_reserve(UInt32(extra.count), bytes, duration)
    guard lead > 0, lead <= limit else { return false }
    extra.append(Extra(pixels: pixels))
    return true
  }
  #if os(macOS) || os(tvOS)
    var prefersPictureReserve = false
    private(set) var reserve = MacPictureReserve()
  #endif
  #if os(macOS) || os(tvOS)
    // The paused clock can already be on the next picture while the layer
    // still displays its predecessor. Index more than 400 ms at 120 Hz
    // without holding any surfaces or consulting a previous seek.
    private struct Receipt {
      weak var pixels: CVPixelBuffer?
      let start, end: Double

      func matches(_ displayed: CVPixelBuffer) -> Bool {
        guard let pixels else { return false }
        if pixels === displayed { return true }
        // AVFoundation can return another wrapper for the same IOSurface.
        // Compare IDs only while both surfaces are alive.
        guard let original = CVPixelBufferGetIOSurface(pixels)?.takeUnretainedValue(),
          let current = CVPixelBufferGetIOSurface(displayed)?.takeUnretainedValue()
        else { return false }
        return IOSurfaceGetID(original) == IOSurfaceGetID(current)
      }
    }
    private var receipts: [Receipt] = []
    private var cursor = 0

    private func record(_ pixels: CVPixelBuffer, start: Double, end: Double) {
      let receipt = Receipt(pixels: pixels, start: start, end: end)
      if receipts.count < 64 {
        receipts.append(receipt)
      } else {
        receipts[cursor] = receipt
        cursor = (cursor + 1) % 64
      }
    }
  #endif

  func displayedPicture() -> CVPixelBuffer? {
    guard let pixels = layer.sampleBufferRenderer.displayedPixelBuffer() else { return nil }
    #if os(macOS) || os(tvOS)
      // A direct broadcast cannot seek or step. The actual paused picture
      // can straddle a timestamp discontinuity. It must still be a surface
      // submitted to this output since its most recent flush.
      if live && inventory?.dash == nil {
        return receipts.contains(where: { $0.matches(pixels) }) ? pixels : nil
      }
      let time = position
      guard
        let latest = receipts.lazy.filter({ $0.start <= time }).max(by: { $0.start < $1.start }),
        time < latest.end, latest.matches(pixels)
      else { return nil }
    #endif
    return pixels
  }
  private var composited = false
  // A detached renderer may never publish a displayed buffer. Keep at most
  // one reference to the first picture after a paused seek. A local
  // thumbnail would omit subtitles and cannot stand in for remote data.
  private var preview: CMSampleBuffer?
  #if os(macOS) || os(tvOS)
    private var remote = false

    func discardRemotePreview() {
      if remote && !composited { preview = nil }
    }
  #endif

  func pausedPreview(at time: Double) -> CVPixelBuffer? {
    guard requestedRate == 0, worker != 0, let preview else { return nil }
    let start = preview.presentationTimeStamp.seconds
    guard start <= time + 0.000001, time < start + preview.duration.seconds else { return nil }
    return preview.imageBuffer
  }
  private var timestamp = 0.0
  private var length = 0.0
  private var live = false
  private(set) var progress = XVPProgress()
  /// How large the latest picture is on a screen, in square pixels.
  private(set) var pictureSize: CGSize? {
    didSet {
      if (pictureSize == nil) != (oldValue == nil) { audio?.isForFilm = pictureSize != nil }
    }
  }
  private(set) var landed: Double?
  private(set) var inventory: XVPMedia?
  private var inventoryChanged = false
  private var messages: [XVPTimedEvent]?

  func takeEvents() -> [XVPTimedEvent]? {
    defer { messages = nil }
    return messages
  }

  private var titles: [(time: Double, text: String)] = []

  func takeTitle() -> String? {
    guard !titles.isEmpty, ready else { return nil }
    let now = position
    var latest: String?
    while let next = titles.first, next.time <= now {
      latest = titles.removeFirst().text
    }
    return latest
  }

  func takeInventory() -> XVPMedia? {
    guard inventoryChanged else { return nil }
    inventoryChanged = false
    return inventory
  }
  var windowCaptions: WindowCaptions?
  private(set) var captions = CaptionTimeline()
  private(set) var secondCaptions = CaptionTimeline()
  private(set) var broadcast = BroadcastTimeline()
  private var stopped: [UInt64] = []
  var retiring: [UInt64] { stopped.filter { xvp_apple_v1_finished($0) == 0 } }
  private var submitted = SubmittedMedia()

  func bufferedRanges(from playhead: TimeInterval) -> [Range<Double>] {
    guard ready, worker != 0, !needsAudioRefill else { return [] }
    return submitted.playable(from: playhead, until: length > 0 && !live ? length : end)
  }
  private var audioDelay: TimeInterval = 0
  private var requestedRate: Float = 0
  private(set) var buffering = false
  private(set) var frameInterval: Double = 0
  var highFrameRate: Bool { frameInterval > 0 && frameInterval < 1 / 40 }
  var measuresCadence = false {
    didSet { if !measuresCadence && oldValue { sourceFPS = 0 } }
  }
  private(set) var sourceFPS: Float = 0
  private var end = 0.0
  private var exhausted = false
  private(set) var needsAudioRefill = false
  private(set) var reverseOnly = false
  var videoFrames: Int { progress.videoFrames }
  var audioBuffers: Int { progress.audioBuffers }
  private(set) var ready = false
  var hasQueuedMedia: Bool { ready && !buffering && end - position > 0.001 }
  var clockRate: Float { clock.rate }
  #if os(macOS)
    private var deferredTarget: CMTime?
    private var firstPictureDeadline: ContinuousClock.Instant?
  #endif
  var position: Double {
    #if os(macOS)
      if let deferredTarget { return deferredTarget.seconds }
    #endif
    return max(0, min(clock.currentTime().seconds, end))
  }

  init() {
    layer.videoGravity = .resizeAspect
    layer.preventsDisplaySleepDuringVideoPlayback = true
    clock.delaysRateChangeUntilHasSufficientMediaData = false
    clock.addRenderer(layer.sampleBufferRenderer)
  }

  // A video-only presentation can use the host clock without starting Core Audio.
  private func audioOutput() -> AVSampleBufferAudioRenderer {
    if let audio { return audio }
    let renderer = AVSampleBufferAudioRenderer()
    renderer.volume = volume
    renderer.isMuted = isMuted
    renderer.isForFilm = pictureSize != nil
    #if os(macOS)
      if let audioDeviceUID { renderer.audioOutputDeviceUniqueID = audioDeviceUID }
    #endif
    clock.addRenderer(renderer)
    audio = renderer
    return renderer
  }

  isolated deinit { stop() }

  func start(
    _ source: PlaybackSource, at target: Double, options: XVPOptions, document: Data?,
    delay: Double, prepare: RequestPreparation? = nil
  ) {
    stop()
    preparation = prepare.map(ReaderPreparation.init)
    inventory = nil
    #if os(macOS) || os(tvOS)
      remote = source.url?.isFileURL == false
    #endif
    allowsReserve = !options.hardware
    audioDelay = options.audioDelay
    reset(at: target)
    worker = (document ?? Data()).withUnsafeBytes { raw -> UInt64 in
      let text = XVPTextSource(
        data: raw.bindMemory(to: UInt8.self).baseAddress, size: UInt(raw.count), delay: delay)
      switch source {
      case .bytes(let provider): return provider.start(at: target, options: options, text: text)
      case .url(let url):
        return url.absoluteString.withCString { address in
          options.json.withCString {
            xvp_apple_v1_start_text(
              address, target, $0, text, preparation?.shared ?? XVPPreparation())
          }
        }
      }
    }
  }

  // The seconds initializer truncates 1.041667 to 1,041,666 ticks.
  // Match the reader's nearest-microsecond timestamps even at that boundary.
  static func clockTime(_ seconds: Double) -> CMTime {
    guard let ticks = Int64(exactly: (seconds * 1_000_000).rounded()) else { return .invalid }
    return CMTime(value: ticks, timescale: 1_000_000)
  }

  private func reset(at target: Double) {
    frameInterval = 0
    sourceFPS = 0
    requestedRate = 0
    buffering = false
    end = target
    exhausted = false
    needsAudioRefill = false
    reverseOnly = false
    progress = XVPProgress()
    landed = nil
    captions = .init()
    secondCaptions = .init()
    broadcast = .init()
    ready = false
    #if os(macOS)
      firstPictureDeadline = nil
      // After a flush, advancing an empty renderer can briefly show the
      // last queued picture. Hold the old clock until the first replacement
      // is enqueued. A backwards jump must precede enqueue to avoid dropping
      // the new picture as late. A superseding seek replaces either choice.
      if target > clock.currentTime().seconds {
        deferredTarget = Self.clockTime(target)
        return
      }
      deferredTarget = nil
    #endif
    clock.setRate(0, time: Self.clockTime(target))
  }

  func setAudioDelay(_ seconds: TimeInterval, duringSeek: Bool = false) -> Bool {
    guard ready || duringSeek, xvp_apple_v1_audio_delay(worker, seconds) != 0 else { return false }
    audioDelay = seconds
    return true
  }

  /// Continue from another position with the same decoder. Rust refuses when
  /// the worker cannot seek or has ended, and the caller then reopens the
  /// source. A seek that arrives before an earlier one has landed replaces it.
  func seek(to target: Double, reverse: Bool = false, hint: UInt64? = nil) -> Bool {
    guard worker != 0 else { return false }
    let accepted: Int32
    #if os(macOS)
      if let hint, !reverse {
        accepted = xvp_apple_v1_seek_notifying(worker, target, hint, macSeekQueued)
      } else {
        accepted =
          reverse ? xvp_apple_v1_reverse_picture(worker, target) : xvp_apple_v1_seek(worker, target)
      }
    #else
      accepted =
        reverse ? xvp_apple_v1_reverse_picture(worker, target) : xvp_apple_v1_seek(worker, target)
    #endif
    guard accepted != 0 else { return false }
    pictureOutput?.reset()
    flush()
    reset(at: target)
    reverseOnly = reverse
    needsAudioRefill = reverse
    return true
  }

  func retire() {
    windowCaptions = nil
    pictureOutput?.reset()
    bearer?.retire()
    bearer = nil
    preparation?.cancel()
    preparation = nil
    preview = nil
    if worker != 0 {
      xvp_apple_v1_stop(worker)
      stopped = retiring + [worker]
      worker = 0
    }
  }

  func stop() {
    retire()
    flush()
  }

  private func flush() {
    messages = nil
    titles.removeAll()
    preview = nil
    clock.rate = 0
    submitted = SubmittedMedia()
    #if os(macOS) || os(tvOS)
      reserve.endBackpressure()
    #endif
    #if os(macOS) || os(tvOS)
      receipts.removeAll(keepingCapacity: true)
      cursor = 0
    #endif
    if let inventory { requireTracks(inventory) }
    pending = nil
    early.removeAll()
    audio?.flush()
    layer.sampleBufferRenderer.flush()
  }

  private func requireTracks(_ inventory: XVPMedia) {
    submitted.select(
      video: inventory.tracks.contains { $0.selected && $0.kind == .video },
      audio: inventory.tracks.contains { $0.selected && $0.kind == .audio })
    #if os(macOS)
      // A picture can make open complete before the first sound arrives.
      // Bind an explicitly chosen device as soon as the audio track is known.
      if submitted.needsAudio, audioDeviceUID != nil { _ = audioOutput() }
    #endif
  }

  /// Move the paused synchronizer to the next enqueued picture without
  /// decoding the GOP again or starting the audio renderer.
  func advancePicture() -> Double? {
    guard ready, clock.rate == 0 else { return nil }
    let next = xvp_apple_v1_next_frame(worker, position, UInt64(videoFrames))
    guard next >= 0 else { return nil }
    preview = nil
    let time = CMTime(value: next, timescale: 1_000_000)
    clock.setRate(0, time: time)
    return time.seconds
  }

  var drained: Bool { exhausted && pending == nil }

  func setRate(_ rate: Float) {
    if rate != 0 { preview = nil }
    requestedRate = rate
    if ready && !buffering { clock.rate = rate }
  }

  // Hold the clock while either renderer is about to run dry, for a file as
  // much as for a broadcast. A clock that runs past the queued media plays
  // silence, and the pictures that arrive late are dropped unseen.
  //
  // A pending sample means a renderer is full or at the lookahead limit.
  // In either case the clock must run before we can enqueue more media.
  private func updateClock() {
    guard ready else { return }
    #if os(macOS)
      if let deadline = firstPictureDeadline {
        if buffering, !exhausted, ContinuousClock.now < deadline { return }
        firstPictureDeadline = nil
      }
    #endif
    let now = position
    let video = (submitted.video.spans.last?.upperBound ?? end) - now
    let sound = (submitted.audio.spans.last?.upperBound ?? end) - now
    let hold =
      !exhausted && pending == nil
      && xvp_apple_v1_buffering(video, sound, buffering ? 1 : 0) != 0
    guard buffering != hold else { return }
    buffering = hold
    // A broadcast then waits once for more, instead of a short moment again and again.
    xvp_apple_v1_ran_dry(worker, hold ? 1 : 0)
    if hold {
      clock.setRate(0, time: Self.clockTime(now))
    } else {
      clock.rate = requestedRate
    }
  }

  enum Event {
    case idle
    case ready(length: Double, live: Bool)
    case native(URL)
    case failed(Int)
    case ended
  }

  /// Move the sound on that is no longer too early.
  private func playEarlySound() {
    guard !needsAudioRefill else { return early.removeAll() }
    let limit = clock.currentTime().seconds + 0.4
    while let next = early.first, next.sound.presentationTimeStamp.seconds <= limit,
      audioOutput().isReadyForMoreMediaData
    {
      submit(sound: next.sound, timestamp: next.timestamp)
      early.removeFirst()
    }
  }

  private func submit(sound: CMSampleBuffer, timestamp: Double) {
    let time = sound.presentationTimeStamp.seconds
    audioOutput().enqueue(sound)
    submitted.audio.submit(time, time + max(0, sound.duration.seconds))
    if let description = sound.formatDescription,
      let stream = CMAudioFormatDescriptionGetStreamBasicDescription(description)
    {
      progress.outputChannels = Int(stream.pointee.mChannelsPerFrame)
    }
    progress.audioBuffers += 1
    progress.audioTimestamp = timestamp
    progress.audioPresentationTime = time
  }

  /// Stop pulling when either renderer is full. Keep one sample across
  /// iterations so a temporarily full renderer never loses a frame.
  func pump(until boundary: Double? = nil, stepping: Bool = false) -> Event {
    if audio?.status == .failed || layer.sampleBufferRenderer.status == .failed {
      return .failed(-6)
    }
    if worker == 0 { return .failed(-7) }
    if !progress.displayReady, videoFrames > 0, layer.isReadyForDisplay {
      progress.displayReady = true
    }
    // Queued frames can lead the output clock. Only wrap the
    // section when playback reaches its boundary.
    if ready, let boundary, position >= boundary { return .ended }
    playEarlySound()
    if exhausted {
      return position >= end - 0.001 ? .ended : .idle
    }
    #if os(macOS) || os(tvOS)
      var heldForPause = false
    #else
      let heldForPause = false
    #endif
    // A picture deliberately held back is not renderer backpressure.
    // Preserve the initial buffering decision until the resume pump.
    defer { if !heldForPause { updateClock() } }
    var first: Event = .idle
    for _ in 0..<12 {
      if pending == nil {
        let value = xvp_apple_v1_poll(worker)
        switch value.kind {
        case .pending:
          if value.code == 401 { bearer?.respond(to: worker) }
          return first
        case .error: return .failed(Int(value.code))
        case .silence: return .failed(-1)
        case .metadata:
          if value.code == 2 {
            guard let batch = try? decodePayload([XVPTimedEvent].self, value.link),
              batch.count <= 128
            else { return .failed(-1) }
            messages = batch
            continue
          }
          if value.code == 1 {
            guard let title = try? decodePayload(String.self, value.link),
              value.timestamp.isFinite, titles.count < 256
            else { return .failed(-1) }
            titles.append((value.timestamp, title))
            continue
          }
          guard let media = try? decodePayload(XVPMedia.self, value.link) else {
            return .failed(-1)
          }
          inventory = media
          requireTracks(media)
          inventoryChanged = true
          continue
        case .caption:
          if value.code == 1 {
            guard let update = try? decodePayload(BroadcastTimeline.Update.self, value.link)
            else { return .failed(-1) }
            broadcast.append(update, at: value.timestamp)
            continue
          }
          if let cue = try? decodePayload(XVPCue.self, value.link) {
            if value.code == 2 {
              secondCaptions.appendEmbedded(cue)
            } else {
              captions.appendEmbedded(cue)
            }
          }
          continue
        case .native:
          guard let link = value.link else { return .failed(-1) }
          defer { xvp_apple_v1_free_link(link) }
          guard let url = URL(string: String(cString: link)) else { return .failed(-1) }
          return .native(url)
        case .ended:
          // A final static MPD can list exactly the fragments we already
          // drained. No new decoder will publish a finite inventory then.
          if let current = inventory, current.live, let dash = current.dash,
            value.length.isFinite, value.length > 0
          {
            live = false
            length = value.length
            inventory = XVPMedia(
              tracks: current.tracks, chapters: current.chapters, duration: length, live: false,
              dash: XVPDASH(
                levels: dash.levels, videoBitrate: dash.videoBitrate,
                audioLanguages: dash.audioLanguages, audioLanguage: dash.audioLanguage,
                recoveries: dash.recoveries, mirroredResources: dash.mirroredResources,
                windowStart: nil, windowEnd: nil))
            inventoryChanged = true
          }
          exhausted = true
          return first
        case .video, .audio:
          guard let sample = value.sample else { return .failed(-4) }
          pending = Unmanaged<CMSampleBuffer>.fromOpaque(sample).takeRetainedValue()
          length = value.length
          live = value.live != 0
          timestamp = value.timestamp
          if value.kind == .video {
            // 1 software, 2 VideoToolbox, and 3 or 4 for the same two with
            // subtitles drawn on a private copy of the picture.
            composited = value.code == 3 || value.code == 4
            progress.usesVideoToolbox = value.code == 2 || value.code == 4
          }
        }
      }
      guard var buffer = pending else { break }
      let time = buffer.presentationTimeStamp.seconds
      let now = clock.currentTime().seconds
      let beyondLimit = ready && !stepping && time > now + 0.4
      let extend =
        prefersLiveDASHReserve && allowsReserve && live && inventory?.dash != nil
        && ready && !stepping && !buffering && clock.rate == 1
      let sampleEnd = time + max(0, buffer.duration.seconds)
      if buffer.imageBuffer == nil, ready, !live, !stepping, submitted.needsVideo,
        beyondLimit || !early.isEmpty, time < now + 3,
        (submitted.video.spans.last?.upperBound ?? now) < now + 0.2
      {
        early.append((buffer, timestamp))
        end = max(end, sampleEnd)
        pending = nil
        continue
      }
      if beyondLimit && !extend { break }
      if buffer.imageBuffer != nil {
        #if os(macOS) || os(tvOS)
          // A paused inline layer can flash its last queued future picture
          // when seeking forward. Keep the next one in the normal pending
          // slot until playback or a single step explicitly needs it.
          if !live, requestedRate == 0, !stepping, videoFrames > 0,
            time > now, layer.superlayer != nil
          {
            heldForPause = true
            break
          }
        #endif
        // A paused renderer can keep old pictures indefinitely. Only the
        // step path has proved that no later enqueued picture remains.
        if stepping && !layer.sampleBufferRenderer.isReadyForMoreMediaData {
          layer.sampleBufferRenderer.flush()
          submitted.video = PresentationSpans()
          #if os(macOS) || os(tvOS)
            reserve.endBackpressure()
          #endif
          #if os(macOS) || os(tvOS)
            receipts.removeAll(keepingCapacity: true)
            cursor = 0
          #endif
        }
        if beyondLimit || !layer.sampleBufferRenderer.isReadyForMoreMediaData {
          let renderer = layer.sampleBufferRenderer
          guard renderer.status == .rendering,
            time >= (submitted.video.spans.last?.upperBound ?? now) - 0.000002,
            let pixels = buffer.imageBuffer
          else { break }
          if extend && buffer.duration.seconds >= 0.025 {
            guard admitLive(pixels, duration: buffer.duration.seconds, lead: time - now)
            else { break }
          } else {
            #if os(macOS) || os(tvOS)
              guard prefersPictureReserve, !stepping, ready, highFrameRate, !buffering,
                clock.rate == 1, layer.superlayer != nil,
                reserve.admit(
                  pixels, duration: buffer.duration.seconds,
                  lead: time - CMTimebaseGetTime(renderer.timebase).seconds)
              else { break }
            #else
              break
            #endif
          }
        } else {
          #if os(macOS) || os(tvOS)
            reserve.endBackpressure()
          #endif
        }
        if let windowCaptions {
          buffer = windowCaptions.copy(
            buffer, cues: captions, second: secondCaptions, composited: composited)
        }
        layer.sampleBufferRenderer.enqueue(buffer)
        #if os(macOS)
          // Give the first queued picture a presentation interval before
          // starting the clock. Slow decoders can otherwise deliver its
          // successor in time for the very same display refresh.
          if !ready, !live, !stepping, layer.superlayer != nil,
            (0.001...0.025).contains(sampleEnd - time)
          {
            firstPictureDeadline = .now + .seconds(sampleEnd - time)
          }
        #endif
        #if os(macOS) || os(tvOS)
          if let pixels = buffer.imageBuffer { record(pixels, start: time, end: sampleEnd) }
        #endif
        if let pictureOutput, let pixels = buffer.imageBuffer {
          pictureOutput.submit(pixels, time: time)
        }
        if videoFrames == 0, requestedRate == 0, !live, !stepping,
          let pixels = buffer.imageBuffer
        {
          let size = CVPixelBufferGetDataSize(pixels)
          if (composited || windowCaptions != nil) && (1...(64 * 1024 * 1024)).contains(size) {
            preview = buffer
          }
          #if os(macOS) || os(tvOS)
            if remote, !composited, layer.superlayer == nil, (1...(8 * 1024 * 1024)).contains(size)
            {
              preview = buffer
            }
          #endif
        }
        submitted.video.submit(time, sampleEnd)
        frameInterval = sampleEnd - time
        progress.pixelFormat = buffer.imageBuffer.map(CVPixelBufferGetPixelFormatType)
        pictureSize = buffer.formatDescription?.presentationDimensions()
        if videoFrames == 0 { progress.firstVideoTime = time }
        progress.videoFrames += 1
        if videoFrames.isMultiple(of: 24) {
          #if os(tvOS)
            let matching = displayProfile.isActive
          #else
            let matching = false
          #endif
          if measuresCadence || matching {
            // Read the same nonblocking Rust snapshot for both consumers.
            let rate = xvp_apple_v1_display_rate(worker, UInt64(videoFrames))
            if measuresCadence { sourceFPS = rate }
            #if os(tvOS)
              if matching { displayProfile.submitted(buffer, rate: rate) }
            #endif
          }
        }
        if composited { progress.compositedFrames += 1 }
        progress.videoTimestamp = timestamp
      } else {
        let audio = audioOutput()
        // A paused audio renderer may never drain, even as the video
        // clock steps forward. Keep no extra PCM queue. If it fills,
        // advance silently and refill from the selected picture on play.
        if stepping && (!audio.isReadyForMoreMediaData || !early.isEmpty) {
          needsAudioRefill = true
        }
        if needsAudioRefill {
          guard stepping else { break }
          pending = nil
          continue
        }
        guard early.isEmpty else { break }
        // The extra audio lead can follow admitted pictures only. Never
        // override the audio renderer's own backpressure.
        if beyondLimit && time > (submitted.video.spans.last?.upperBound ?? now) { break }
        guard audio.isReadyForMoreMediaData else { break }
        submit(sound: buffer, timestamp: timestamp)
      }
      #if DEBUG
        Self.observeSubmission?(self, buffer)
      #endif
      if !ready {
        ready = true
        // Start held. The clock runs once Rust finds enough queued media.
        buffering = true
        // A delayed first PCM buffer must not advance the video clock.
        let start = buffer.imageBuffer == nil ? time - max(0, audioDelay) : time
        // A sparse picture can cover a seek target for a whole second.
        // Keep the requested clock within that picture's interval.
        let current = clock.currentTime().seconds
        #if os(macOS)
          let destination = max(deferredTarget?.seconds ?? current, start)
          deferredTarget = nil
        #else
          let destination = max(current, start)
        #endif
        landed = destination
        if destination > current {
          clock.setRate(0, time: Self.clockTime(destination))
        }
        first = .ready(length: length, live: live)
      }
      end = max(end, sampleEnd)
      pending = nil
      if stepping && buffer.imageBuffer != nil { break }
    }
    return first
  }
}

/// Match foreground high-frame-rate video to display refresh. The owner
/// keeps a timer fallback because display callbacks can stop during PiP.
@MainActor
final class DisplayPump: NSObject {
  private let tick: @MainActor () -> Void
  private(set) var lastTick: ContinuousClock.Instant?
  private var link: CADisplayLink?
  #if os(iOS)
    private weak var scene: UIWindowScene?

    var followsScene: Bool {
      scene === (host?.delegate as? UIView)?.window?.windowScene
    }
  #endif
  private(set) var timing: XVPDisplayTiming?

  func setHint(source: Float, preferred: Float?) {
    guard preferred != timing?.preferredHz || (preferred != nil && timing?.sourceFPS != source)
    else { return }
    if let preferred {
      var next = XVPDisplayTiming()
      next.sourceFPS = source
      next.preferredHz = preferred
      timing = next
      link?.preferredFrameRateRange = CAFrameRateRange(
        minimum: 40, maximum: max(60, preferred), preferred: preferred)
    } else {
      timing = nil
      link?.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 60, preferred: 60)
    }
  }
  // SwiftUI can transfer the sample layer to another view between two ticks.
  // A display link created by the old view follows its window indefinitely.
  private(set) weak var host: CALayer?

  init(layer: AVSampleBufferDisplayLayer, tick: @escaping @MainActor () -> Void) {
    self.tick = tick
    host = layer.superlayer
    super.init()
    #if os(macOS)
      // View-bound links follow the window when it moves between displays.
      let view = layer.superlayer?.delegate as? NSView
      guard
        let link = view?.displayLink(target: self, selector: #selector(refresh))
          ?? NSScreen.main?.displayLink(target: self, selector: #selector(refresh))
      else { return }
    #elseif os(iOS)
      scene = (host?.delegate as? UIView)?.window?.windowScene
      var bound: CADisplayLink?
      #if compiler(>=6.4)
        if #available(iOS 27, *) {
          bound = scene?.displayLink(target: self, selector: #selector(refresh))
        }
      #endif
      let link = bound ?? CADisplayLink(target: self, selector: #selector(refresh))
    #else
      let link = CADisplayLink(target: self, selector: #selector(refresh))
    #endif
    link.preferredFrameRateRange = CAFrameRateRange(minimum: 60, maximum: 60, preferred: 60)
    link.add(to: .main, forMode: .common)
    self.link = link
  }

  @objc private func refresh() {
    lastTick = .now
    if let link { timing?.record(link.timestamp) }
    tick()
  }

  func stop() {
    link?.invalidate()
    link = nil
  }
}

extension CaptionTimeline {
  fileprivate mutating func appendEmbedded(_ cue: XVPCue) {
    if cues.count >= 256 { self = CaptionTimeline(Array(cues.suffix(128))) }
    append(cue)
  }
}
