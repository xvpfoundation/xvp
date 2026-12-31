import AppKit
import XVP

extension Session {
  // MARK: Playing

  /// The controls appear with a pause and go with the film, so no notice says it again.
  func togglePlayback() {
    guard failure == nil else { return tryAgain() }
    if scrubbing.isActive { return scrubbing.toggleResume() }
    player.togglePlayback()
  }

  func skip(forward: Bool, by distance: Int? = nil, quietly: Bool = false) {
    guard canSeek else { return }
    let seconds = distance ?? preferences.skip
    if seconds == preferences.skip {
      if forward { forwardSkips &+= 1 } else { backwardSkips &+= 1 }
    }
    if !canGoBack { scrubbing.previous = player.currentTime }
    player.skip(by: Double(forward ? seconds : -seconds))
    moveChapterTimer(to: player.seekTarget)
    resumedAt = nil
    if !quietly { showPosition(forward ? "goforward.\(seconds)" : "gobackward.\(seconds)") }
  }

  func step(forward: Bool) {
    guard player.canStep else { return }
    isStepping = true
    player.step(forward ? .forward : .backward)
    notices.show(
      forward ? "forward.frame.fill" : "backward.frame.fill",
      forward ? String(localized: .macNextFrame) : String(localized: .macPreviousFrame))
  }

  func seek(to time: TimeInterval, quietly: Bool = false) {
    guard canSeek else { return }
    scrubbing.previous = player.currentTime
    player.seek(to: time)
    moveChapterTimer(to: player.seekTarget)
    resumedAt = nil
    if !quietly { showPosition("clock") }
  }

  var canGoBack: Bool {
    guard canSeek, !scrubbing.isActive, let previous = scrubbing.previous else { return false }
    return player.timeline?.seekableRange.contains(previous) == true
  }

  func goBack() {
    guard canGoBack, let time = scrubbing.previous else { return }
    if player.repeatedSection?.contains(time) == false { player.repeatedSection = nil }
    seek(to: time)
    scrubbing.previous = nil
  }

  func startOver() {
    guard let start = player.timeline?.seekableRange.lowerBound else { return }
    seek(to: start)
    player.play()
  }

  func dismissResume() { resumedAt = nil }

  /// Seek to a fraction of the available range.
  func seek(toShare share: Double) {
    guard let range = player.timeline?.seekableRange else { return }
    seek(to: range.lowerBound + (range.upperBound - range.lowerBound) * share)
  }

  func showScrubbing() { showPosition("arrow.left.and.right") }

  private func showPosition(_ symbol: String) {
    let time = scrubbing.time ?? player.currentTime
    guard let range = player.timeline?.seekableRange, range.upperBound > range.lowerBound else {
      return
    }
    let length = player.duration
    let text = Timecode.text(time, in: length)
    notices.show(
      symbol, length.map { "\(text) / \(Timecode.text($0, in: $0))" } ?? text,
      level: (time - range.lowerBound) / (range.upperBound - range.lowerBound))
  }

  func cycleRepetition() {
    queue.repetition =
      switch queue.repetition {
      case .off: .all
      case .all: canRepeatItem ? .one : .off
      case .one: .off
      }
  }

  /// Chapter and bookmark stops must leave room for the ends, loop and drag origin.
  func stops(apart distance: TimeInterval) -> [TimeInterval] {
    guard let range = player.timeline?.seekableRange else { return [] }
    var stops = [range.lowerBound, range.upperBound]
    if let loop = player.repeatedSection { stops += [loop.lowerBound, loop.upperBound] }
    stops += [loopStart, scrubbing.origin].compactMap(\.self)
    for start in chapters.map(\.start) + markers.map(\.time)
    where stops.allSatisfy({ abs($0 - start) >= distance }) {
      stops.append(start)
    }
    return stops
  }

  // MARK: Speed

  static let speeds: [Double] = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4]

  func setSpeed(_ speed: Double, quietly: Bool = false) {
    guard speed == 1 || !isBroadcast else { return }
    player.rate = speed
    if !quietly { notices.show("gauge.with.dots.needle.67percent", Self.name(ofSpeed: speed)) }
  }

  func changeSpeed(faster: Bool) {
    let next =
      faster
      ? Self.speeds.first { $0 > player.rate + 0.01 }
      : Self.speeds.last { $0 < player.rate - 0.01 }
    setSpeed(next ?? player.rate)
  }

  /// Passing nil on release restores the original speed and play state.
  func goFast(_ level: Int?) {
    if let level {
      // A film that ended would begin again.
      if player.status == .ended { return }
      let begins = calm == nil
      let calm = calm ?? (player.rate, player.isPlaying)
      self.calm = calm
      player.rate = max(calm.rate, Double(level + 1))
      if begins, !player.isPlaying { player.play() }
      resumedAt = nil
      notices.show("forward.fill", Self.name(ofSpeed: player.rate), for: .seconds(3600))
    } else if let calm {
      self.calm = nil
      player.rate = calm.rate
      if !calm.isPlaying { player.pause() }
      notices.clear()
    }
  }

  static func name(ofSpeed speed: Double) -> String {
    speed == 1
      ? String(localized: .macNormalSpeed)
      : speed.formatted(.number.precision(.fractionLength(0...2))) + "×"
  }

  // MARK: Sound

  func setVolume(_ volume: Double, quietly: Bool = false) {
    let volume = min(max(volume, 0), 1)
    player.volume = Float(volume)
    if volume > 0 {
      player.isMuted = false
      lastVolume = volume
    }
    preferences.volume = volume
    if !quietly { showVolume() }
  }

  func changeVolume(by share: Double) { setVolume(Double(player.volume) + share) }

  var isSilent: Bool { player.isMuted || player.volume == 0 }

  func toggleMute(quietly: Bool = false) {
    if player.volume == 0 {
      // A drag to zero can leave the last volume barely audible.
      setVolume(max(lastVolume, 0.3), quietly: true)
    } else {
      player.isMuted.toggle()
    }
    if !quietly { showVolume() }
  }

  private func showVolume() {
    let volume = player.isMuted ? 0 : Double(player.volume)
    notices.show(
      volumeSymbol,
      player.isMuted
        ? String(localized: .macMuted)
        : String(localized: .macVolume(volume.formatted(.percent.precision(.fractionLength(0))))),
      level: volume)
  }

  var volumeSymbol: String { isSilent ? "speaker.slash.fill" : "speaker.wave.3.fill" }

  // MARK: Loops

  /// The first time it marks the start, the second time the end, and then it ends the loop.
  func markLoop() {
    guard canSeek, canRepeatItem else { return }
    if player.repeatedSection != nil {
      player.repeatedSection = nil
      notices.show("repeat", String(localized: .macLoopOff))
    } else if let start = loopStart {
      let now = player.currentTime
      loopStart = nil
      guard abs(now - start) >= 0.1 else {
        return notices.show("repeat", String(localized: .macLoopOff))
      }
      player.repeatedSection = min(start, now)...max(start, now)
      notices.show(
        "repeat",
        String(
          localized: .macLoopFromTo(
            Timecode.precise(min(start, now)), Timecode.precise(max(start, now)))),
        for: .seconds(2))
    } else {
      loopStart = player.currentTime
      notices.show(
        "repeat", String(localized: .macLoopStartsAt(Timecode.precise(player.currentTime))),
        for: .seconds(2))
    }
  }

  var loopTitle: String {
    if player.repeatedSection != nil { return String(localized: .macClearLoop) }
    return loopStart == nil
      ? String(localized: .macSetLoopStart) : String(localized: .macSetLoopEnd)
  }

  // MARK: Chapters

  var chapters: [XVPChapter] { player.info.chapters }

  func goToChapter(forward: Bool) {
    let time = player.currentTime
    let target =
      forward
      ? chapters.first { $0.start > time + 0.1 }
      // Shortly after the start of a chapter, go to the one before.
      : chapters.last { $0.start < time - 3 } ?? chapters.first
    if let target { go(to: target) }
  }

  func go(to chapter: XVPChapter) {
    seek(to: chapter.start, quietly: true)
    notices.show("book.pages", Self.name(of: chapter, in: chapters), for: .seconds(1.5))
  }

  static func name(of chapter: XVPChapter, in chapters: [XVPChapter]) -> String {
    let number = (chapters.firstIndex { $0.start == chapter.start } ?? 0) + 1
    return chapter.title.isEmpty ? String(localized: .macChapter(number)) : chapter.title
  }
}
