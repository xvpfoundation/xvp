import AppKit
import Observation
import SwiftUI
import XVP

/// Everything behind one window: the player, its playlist, and what the viewer chose for it.
/// Menus, keys, gestures and buttons all call the same functions of this.
@Observable final class Session {
  /// What the side panel shows.
  enum Panel: String, CaseIterable, Identifiable {
    case playlist, chapters, video, audio, subtitles

    var id: Self { self }
    var title: String { rawValue.capitalized }
    var symbol: String {
      switch self {
      case .playlist: "list.bullet"
      case .chapters: "book.pages"
      case .video: "slider.horizontal.3"
      case .audio: "speaker.wave.2"
      case .subtitles: "captions.bubble"
      }
    }
  }

  /// Something that went wrong next to the film, such as a subtitle file that is none.
  struct Problem: Equatable {
    var title: String
    var reason: String
  }

  /// A picture that stands still.
  struct Still: Equatable {
    var item: PlaybackQueue.Item.ID?
    var time: TimeInterval
  }

  private struct Place {
    var url: URL
    var time: TimeInterval
    var duration: TimeInterval
    var isSound: Bool
  }

  /// What a live stream offers now.
  private struct LiveWindow: Equatable {
    var isLive: Bool
    var range: ClosedRange<TimeInterval>?
  }

  let player: Player
  let queue: PlaybackQueue
  let scrubbing: Scrubbing
  let chrome = Chrome()
  let notices = Notices()
  let preferences: Preferences
  @ObservationIgnored let history: History

  var panel: Panel?
  var picture = PictureSettings()
  var problem: Problem?
  var asksForTime = false
  /// The subtitles that the viewer wants to have translated.
  private(set) var translated: String?
  @ObservationIgnored private var playsAfterTranslation = false
  /// What the viewer selected in the picture.
  @ObservationIgnored var selectedWords = ""
  /// Where the loop begins, while nobody said where it ends.
  private(set) var loopStart: TimeInterval?
  /// Where the film went on from the last time. Nil once the viewer knows.
  private(set) var resumedAt: TimeInterval?
  /// Whether the window fills the screen. The window says so.
  var isFullScreen = false
  /// Whether the window stays above all others.
  var floats = false
  /// Where the controls are in the window, so that subtitles stay above them.
  var controlsFrame: CGRect?

  @ObservationIgnored weak var window: PlayerWindowController?
  @ObservationIgnored private var opening: Task<Void, Never>?
  @ObservationIgnored private var watch: Task<Void, Never>?
  /// The item that has begun, so that its files and its cover were looked for.
  @ObservationIgnored private var begun: PlaybackQueue.Item.ID?
  @ObservationIgnored private var lastSubtitles: MediaTrack.ID?
  @ObservationIgnored private var isStepping = false
  /// How the film played before somebody held the button to go fast.
  @ObservationIgnored private var calm: (rate: Double, isPlaying: Bool)?
  @ObservationIgnored private var place: Place?
  /// The last volume that could be heard, for whoever turns the sound on again.
  @ObservationIgnored private var lastVolume: Double
  /// The film that has no picture for the system yet.
  @ObservationIgnored private var lacksPoster: PlaybackQueue.Item.ID?
  /// For how many seconds the film played without a stop.
  @ObservationIgnored private var calmSeconds = 0
  /// The files with subtitles that the viewer added to this item.
  @ObservationIgnored private var ownSubtitles: [URL] = []
  /// The files with subtitles that came together with the film that opens now.
  @ObservationIgnored private var arriving: [URL] = []
  /// What the player has of these files, and of those that were next to the film.
  @ObservationIgnored private var fromFiles: [URL: MediaTrack.ID] = [:]

  /// The items of the playlist that nobody asked for, because they were next to the film.
  private var found: Set<PlaybackQueue.Item.ID> = []

  /// Whether a live stream keeps enough of what was on to go back to. Nil until it plays.
  private(set) var keepsPast: Bool?
  /// A live stream with less before the place of the viewer needs no timeline, in seconds.
  /// The web player has the same rule.
  private static let leastPast: TimeInterval = 20

  init(preferences: Preferences = .shared, history: History = .shared) {
    let player = Player()
    self.player = player
    self.preferences = preferences
    self.history = history
    queue = PlaybackQueue(player: player)
    scrubbing = Scrubbing(player: player)
    lastVolume = preferences.volume
    player.volume = Float(preferences.volume)
    follow(self) {
      $0.queue.currentItem?.id
    } _: { session, id in
      session.itemChanged(id)
    }
    follow(self) {
      $0.player.status
    } _: { session, status in
      session.statusChanged(status)
    }
    follow(self) {
      LiveWindow(isLive: $0.player.isLive, range: $0.player.timeline?.seekableRange)
    } _: { session, _ in
      session.notePast()
    }
    follow(self) {
      $0.goesOn
    } _: {
      $0.queue.advancesAutomatically = $1
    }
    watch = Task { [weak self] in
      var seconds = 0
      while !Task.isCancelled {
        try? await Task.sleep(for: .seconds(1))
        self?.notePlace()
        self?.noteCalm()
        seconds += 1
        if seconds.isMultiple(of: 15) { self?.savePlace() }
      }
    }
  }

  isolated deinit {
    watch?.cancel()
    opening?.cancel()
  }

  // MARK: What it plays

  var url: URL? { queue.currentItem?.source.url }

  /// The name of the file or the address. The window shows it.
  var title: String { queue.currentItem?.nowPlaying?.title ?? "XVP" }

  /// Whether this is sound without a picture.
  var isMusic: Bool {
    guard let url else { return false }
    switch player.status {
    case .idle, .loading, .failed: return MediaFiles.isAudio(url)
    default: return player.pictureSize == nil && player.videoTracks.isEmpty
    }
  }

  /// Whether it plays, or will again once nobody scrubs.
  var isPlaying: Bool { player.isPlaying || scrubbing.resumes }

  var failure: PlaybackError? {
    if case .failed(let error) = player.status { error } else { nil }
  }

  /// The size of the picture as the viewer wants to see it.
  var pictureSize: CGSize? { player.pictureSize.map(picture.size(of:)) }

  var canSeek: Bool {
    guard let range = player.timeline?.seekableRange else { return false }
    return failure == nil && range.upperBound > range.lowerBound
      && (!player.isLive || keepsPast == true)
  }

  var isFile: Bool { url?.isFileURL ?? false }

  /// Whether there is nothing to go to, because the source keeps next to nothing of what was on.
  var isBroadcast: Bool { player.isLive && keepsPast == false }

  /// Once there was enough to go back to, the timeline stays, so that it does not come and go.
  private func notePast() {
    guard player.isLive, keepsPast != true, [.playing, .paused].contains(player.status) else {
      return
    }
    let past = player.timeline.map {
      // Not every source says how far from its end it is watched.
      min($0.liveEdge, player.currentTime) - $0.seekableRange.lowerBound
    }
    keepsPast = (past ?? 0) >= Self.leastPast
    // What is sent right now cannot be had any faster, and nothing would show the speed.
    if isBroadcast, player.rate != 1 { player.rate = 1 }
  }

  // MARK: Opening

  /// Play these files and addresses. Several of them, or a folder, become a playlist.
  func open(_ urls: [URL]) {
    let subtitles = urls.filter(MediaFiles.isSubtitles)
    let media = urls.filter { !MediaFiles.isSubtitles($0) }
    guard !media.isEmpty else {
      Task { await addSubtitles(subtitles, selects: true) }
      return
    }
    opening?.cancel()
    leavePlace()
    opening = Task {
      let isOne = await MediaFiles.isSingle(media)
      guard !Task.isCancelled else { return }
      if isOne {
        arriving = subtitles
        play(items(media.map { ($0, nil) }))
        await addNeighbors(of: media[0])
      } else {
        await openAll(media, with: subtitles)
      }
    }
  }

  private func openAll(_ urls: [URL], with subtitles: [URL]) async {
    let found = await MediaFiles.media(in: urls)
    guard !Task.isCancelled else { return }
    if found.isEmpty {
      let name = urls.first?.lastPathComponent ?? ""
      let problem = Problem(
        title: "Nothing to play", reason: "There are no films and no songs in “\(name)”.")
      if queue.items.isEmpty {
        Windows.shared.giveUp(self, because: problem)
      } else {
        self.problem = problem
      }
      return
    }
    arriving = subtitles
    play(items(found))
  }

  /// Put the other films of a folder around the one that plays.
  private func addNeighbors(of file: URL) async {
    guard preferences.addsNeighbors, file.isFileURL else { return }
    guard let (files, index) = await MediaFiles.around(file), !Task.isCancelled, files.count > 1,
      let current = queue.currentItem, current.source.url == file
    else { return }
    var items = items(files.map { ($0, nil) })
    items[index] = current
    queue.items = items
    found = Set(items.map(\.id)).subtracting([current.id])
  }

  /// Whether the end of this film starts the next one. Somebody who opens one film does not
  /// ask for the others of its folder, unless they are songs or the episodes of a series.
  private var goesOn: Bool {
    // The next film would start while somebody still drags this one to its end.
    guard preferences.playsNext, !scrubbing.isActive else { return false }
    if queue.repetition == .all { return true }
    guard let index = queue.currentIndex, !queue.items.isEmpty else { return true }
    let next = queue.items[(index + 1) % queue.items.count]
    guard found.contains(next.id), let url, let following = next.source.url else { return true }
    return MediaFiles.isAudio(following) || MediaLibrary.follows(following, after: url)
  }

  /// Mix what comes after this item. From then on the playlist is what the viewer wants.
  func shuffle() {
    queue.shuffle()
    found = []
  }

  func move(from places: IndexSet, to place: Int) {
    queue.items.move(fromOffsets: places, toOffset: place)
    found = []
  }

  /// Add to the end of the playlist, or play if there is none. The films that were next to
  /// this one come after those that somebody asked for.
  func append(_ urls: [URL]) {
    guard !queue.items.isEmpty else { return open(urls) }
    Task {
      let found = await MediaFiles.media(in: urls)
      let last = queue.items.lastIndex { !self.found.contains($0.id) } ?? queue.items.count - 1
      queue.items.insert(contentsOf: items(found), at: last + 1)
      let count = found.count
      notices.show("text.badge.plus", count == 1 ? "Added to playlist" : "Added \(count) files")
    }
  }

  private func items(_ files: [(url: URL, title: String?)]) -> [PlaybackQueue.Item] {
    var options = PlaybackOptions()
    if !preferences.audioLanguage.isEmpty { options.audioLanguage = preferences.audioLanguage }
    switch preferences.subtitleLanguage {
    case "": break
    case Preferences.noSubtitles: options.subtitleLanguages = []
    case let language: options.subtitleLanguages = [language]
    }
    let positions = preferences.resumes ? history.positions : [:]
    return files.map { url, title in
      options.start = positions[url]
      return PlaybackQueue.Item(
        MediaSource(url), options: options,
        nowPlaying: NowPlaying(title: title ?? MediaAddress.title(url)))
    }
  }

  private func play(_ items: [PlaybackQueue.Item]) {
    found = []
    queue.items = items
    if let first = items.first { play(first.id) }
  }

  /// Play an item of the playlist. The window shows what goes wrong.
  func play(_ id: PlaybackQueue.Item.ID) {
    leavePlace()
    Task { try? await queue.play(id) }
  }

  func playNext() {
    guard queue.hasNext else { return }
    leavePlace()
    Task { try? await queue.next() }
  }

  func playPrevious() {
    guard queue.hasPrevious else { return }
    leavePlace()
    Task { try? await queue.previous() }
  }

  /// Open the same film again after a failure.
  func tryAgain() {
    if let id = queue.currentItem?.id { play(id) }
  }

  /// The window closes.
  func close() {
    savePlace()
    opening?.cancel()
    watch?.cancel()
    if player.pictureInPicture.isActive { player.pictureInPicture.stop() }
    player.close()
  }

  // MARK: What follows

  private func itemChanged(_ id: PlaybackQueue.Item.ID?) {
    // The system goes to another film without asking here first.
    leavePlace()
    scrubbing.cancel()
    begun = nil
    lacksPoster = nil
    keepsPast = nil
    lastSubtitles = nil
    ownSubtitles = []
    fromFiles = [:]
    loopStart = nil
    picture = PictureSettings()
    guard let item = queue.currentItem else { return }
    // They belong to the film that they were opened with.
    ownSubtitles = arriving
    arriving = []
    resumedAt = item.options.start
    window?.titleChanged()
    // One that follows without a gap plays already, and no new status will say so.
    if player.status == .playing { statusChanged(.playing) }
  }

  private func statusChanged(_ status: PlaybackStatus) {
    chrome.leavesByItself = status == .playing || status.isWaiting
    chrome.hold(.failure, failure != nil)
    // The controls go, and whoever drags on them cannot let go of them any more.
    if failure != nil {
      scrubbing.end()
      showFailure()
    }
    if status != .playing { calmSeconds = 0 }
    notePast()
    // Who goes from frame to frame wants to see the frames.
    if status == .playing { isStepping = false }
    if !chrome.leavesByItself, !isStepping { chrome.show() }
    switch status {
    case .playing, .paused, .buffering:
      guard let id = queue.currentItem?.id, begun != id else { return }
      begun = id
      Task { await itemBegan(id) }
    case .ended: leavePlace()
    // The same item can open again, and then its files have to come again too.
    case .idle, .loading: begun = nil
    default: break
    }
  }

  /// The small window shows only the last picture. The reason and the way to try again are in
  /// the window that it came from.
  private func showFailure() {
    guard player.pictureInPicture.isActive else { return }
    player.pictureInPicture.stop()
    window?.showQuietly()
  }

  private func itemBegan(_ id: PlaybackQueue.Item.ID) async {
    // The title of a song comes from its file.
    describe(id)
    // Only what plays is worth finding again.
    if let url { history.open(url, title: title) }
    if let url, url.isFileURL {
      // The old one is from another place in the film.
      Posters.shared.forget(url)
      NSDocumentController.shared.noteNewRecentDocumentURL(url)
      if let bookmark = await MediaFiles.bookmark(of: url) {
        history.remember(bookmark, of: url)
      }
    }
    var files: [URL] = []
    if let url, url.isFileURL, preferences.findsSubtitles {
      files = await MediaFiles.sidecars(of: url)
    }
    guard begun == id else { return }
    let own = ownSubtitles
    let missing = own.filter(isMissing)
    await addSubtitles(
      files.filter { !own.contains($0) && isMissing($0) }, selects: false, to: id)
    // A file that came while the film was loading is what the viewer chose last.
    await addSubtitles(missing, selects: missing.count == own.count, to: id)
    guard begun == id else { return }
    findPoster(for: id)
  }

  /// The tracks stay if only the way changed in which the film plays.
  private func isMissing(_ file: URL) -> Bool {
    guard let id = fromFiles[file] else { return true }
    return !player.subtitleTracks.contains { $0.id == id }
  }

  /// The system shows a film with a picture of it, as the list of the last films does.
  private func findPoster(for id: PlaybackQueue.Item.ID) {
    guard !isMusic, player.nowPlaying?.artwork == nil else { return }
    if let cover = player.info.artwork.flatMap(NSImage.init(data:))?
      .cgImage(forProposedRect: nil, context: nil, hints: nil)
    {
      showPoster(cover, for: id)
    } else if isFile {
      lacksPoster = id
    }
  }

  /// A picture out of the film reads the file a second time, so the film goes first.
  private func noteCalm() {
    guard player.status == .playing else { return }
    calmSeconds += 1
    guard calmSeconds >= 5, let id = lacksPoster, id == queue.currentItem?.id, let url,
      let duration = player.duration
    else { return }
    lacksPoster = nil
    Task {
      let image = try? await XVPMedia.thumbnail(url, at: duration * 0.2, maximumSize: 600)
      if let image { showPoster(image, for: id) }
    }
  }

  private func showPoster(_ image: CGImage, for id: PlaybackQueue.Item.ID) {
    // A new picture also takes the controls of the system, so not from another film that plays.
    let othersPlay = Windows.shared.players.contains {
      $0.session !== self && $0.session.player.isPlaying
    }
    guard begun == id, player.isPlaying || !othersPlay else { return }
    player.nowPlaying?.artwork = image
  }

  /// Tell the system who sings, and show the cover.
  private func describe(_ id: PlaybackQueue.Item.ID) {
    guard isMusic, let index = queue.items.firstIndex(where: { $0.id == id }) else { return }
    let info = player.info
    var shown = NowPlaying(title: info.title ?? title)
    shown.artist = info.tags["artist"]
    shown.album = info.tags["album"]
    shown.artwork = info.artwork.flatMap { NSImage(data: $0) }?
      .cgImage(forProposedRect: nil, context: nil, hints: nil)
    player.nowPlaying = shown
    queue.items[index].nowPlaying = shown
    window?.titleChanged()
  }

  private func notePlace() {
    guard let url, player.status.isActive || player.status == .ended, !player.isLive,
      let duration = player.duration, begun == queue.currentItem?.id
    else { return }
    place = Place(
      url: url, time: player.status == .ended ? duration : player.currentTime,
      duration: duration, isSound: isMusic)
  }

  /// Write down how far the viewer got.
  func savePlace() {
    notePlace()
    guard let place else { return }
    history.keep(
      place.url, position: place.time, duration: place.duration, isSound: place.isSound)
  }

  /// The viewer leaves this item, and the playlist goes on from here when it comes back. While
  /// it plays, a change of its item would only draw the list again.
  private func leavePlace() {
    savePlace()
    guard let place else { return }
    self.place = nil
    guard preferences.resumes,
      let index = queue.items.firstIndex(where: { $0.source.url == place.url })
    else { return }
    let start = history.position(of: place.url)
    if queue.items[index].options.start != start { queue.items[index].options.start = start }
  }

  // MARK: Playing

  /// The controls appear with a pause and go with the film, so no notice says it again.
  func togglePlayback() {
    guard failure == nil else { return tryAgain() }
    player.togglePlayback()
  }

  func skip(forward: Bool, by distance: Int? = nil, quietly: Bool = false) {
    guard canSeek else { return }
    let seconds = distance ?? preferences.skip
    player.skip(by: Double(forward ? seconds : -seconds))
    resumedAt = nil
    if !quietly { showPosition(forward ? "goforward.\(seconds)" : "gobackward.\(seconds)") }
  }

  func step(forward: Bool) {
    guard player.canStep else { return }
    isStepping = true
    player.step(forward ? .forward : .backward)
    notices.show(
      forward ? "forward.frame.fill" : "backward.frame.fill",
      forward ? "Next frame" : "Previous frame")
  }

  func seek(to time: TimeInterval, quietly: Bool = false) {
    guard canSeek else { return }
    player.seek(to: time)
    resumedAt = nil
    if !quietly { showPosition("clock") }
  }

  func startOver() {
    guard let start = player.timeline?.seekableRange.lowerBound else { return }
    seek(to: start)
    player.play()
  }

  func dismissResume() { resumedAt = nil }

  /// Go to a share of the film.
  func seek(toShare share: Double) {
    guard let range = player.timeline?.seekableRange else { return }
    seek(to: range.lowerBound + (range.upperBound - range.lowerBound) * share)
  }

  /// Say where two fingers are in the film.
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
      case .all: .one
      case .one: .off
      }
  }

  /// Where a hand on the timeline can rest: the ends, the loop, where it came from, and the
  /// chapters that have enough room around them.
  func stops(apart distance: TimeInterval) -> [TimeInterval] {
    guard let range = player.timeline?.seekableRange else { return [] }
    var stops = [range.lowerBound, range.upperBound]
    if let loop = player.repeatedSection { stops += [loop.lowerBound, loop.upperBound] }
    stops += [loopStart, scrubbing.origin].compactMap(\.self)
    for start in chapters.map(\.start) where stops.allSatisfy({ abs($0 - start) >= distance }) {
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

  /// Play fast for as long as somebody holds a button, and faster the harder they press. Nil
  /// ends it.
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
    speed == 1 ? "Normal Speed" : speed.formatted(.number.precision(.fractionLength(0...2))) + "×"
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

  /// Whether nothing can be heard, for either reason.
  var isSilent: Bool { player.isMuted || player.volume == 0 }

  func toggleMute(quietly: Bool = false) {
    if player.volume == 0 {
      // A hand on its way to zero passes volumes that nobody hears.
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
        ? "Muted" : "Volume \(volume.formatted(.percent.precision(.fractionLength(0))))",
      level: volume)
  }

  var volumeSymbol: String {
    if isSilent { return "speaker.slash.fill" }
    return switch player.volume {
    case ..<0.34: "speaker.wave.1.fill"
    case ..<0.67: "speaker.wave.2.fill"
    default: "speaker.wave.3.fill"
    }
  }

  // MARK: Loops

  /// The first time it marks the start, the second time the end, and then it ends the loop.
  func markLoop() {
    guard canSeek else { return }
    if player.repeatedSection != nil {
      player.repeatedSection = nil
      notices.show("repeat", "Loop off")
    } else if let start = loopStart {
      let now = player.currentTime
      loopStart = nil
      guard abs(now - start) >= 0.1 else { return notices.show("repeat", "Loop off") }
      player.repeatedSection = min(start, now)...max(start, now)
      notices.show(
        "repeat",
        "Loop from \(Timecode.text(min(start, now))) to \(Timecode.text(max(start, now)))",
        for: .seconds(2))
    } else {
      loopStart = player.currentTime
      notices.show(
        "repeat", "Loop starts at \(Timecode.text(player.currentTime))", for: .seconds(2))
    }
  }

  var loopTitle: String {
    if player.repeatedSection != nil { return "Clear Loop" }
    return loopStart == nil ? "Set Loop Start" : "Set Loop End"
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
    player.seek(to: chapter.start)
    resumedAt = nil
    notices.show("book.pages", Self.name(of: chapter, in: chapters), for: .seconds(1.5))
  }

  static func name(of chapter: XVPChapter, in chapters: [XVPChapter]) -> String {
    let number = (chapters.firstIndex { $0.start == chapter.start } ?? 0) + 1
    return chapter.title.isEmpty ? "Chapter \(number)" : chapter.title
  }

  // MARK: Subtitles

  private func language(ofSubtitles file: URL) -> String {
    url.flatMap { MediaLibrary.language(ofSubtitles: file, for: $0) } ?? ""
  }

  /// Add them to one item, or to the one that plays. Another can come while a file is read.
  func addSubtitles(
    _ files: [URL], selects: Bool, to item: PlaybackQueue.Item.ID? = nil
  ) async {
    let item = item ?? queue.currentItem?.id
    guard !files.isEmpty, item == queue.currentItem?.id else { return }
    if selects { ownSubtitles += files.filter { !ownSubtitles.contains($0) } }
    var added: [MediaTrack] = []
    for file in files {
      do {
        let data = try await MediaFiles.read(file)
        guard item == queue.currentItem?.id else { return }
        let language = language(ofSubtitles: file)
        // A language says enough, unless two files have the same one.
        let isClear =
          !language.isEmpty && files.count { self.language(ofSubtitles: $0) == language } == 1
        let label = isClear ? "" : file.deletingPathExtension().lastPathComponent
        let track = try await player.addSubtitles(data, label: label, language: language)
        guard item == queue.currentItem?.id else { return }
        fromFiles[file] = track.id
        added.append(track)
      } catch let error as PlaybackError where error.reason == .cancelled {
        return
      } catch {
        guard item == queue.currentItem?.id else { return }
        // Nobody asked for a file that the player found by itself.
        guard selects else { continue }
        ownSubtitles.removeAll { $0 == file }
        problem = Problem(
          title: "Cannot add “\(file.lastPathComponent)”", reason: error.localizedDescription)
      }
    }
    guard item == queue.currentItem?.id else { return }
    if selects, let track = added.first {
      choose(subtitles: track)
    } else if player.selectedSubtitleTrack == nil,
      preferences.subtitleLanguage != Preferences.noSubtitles
    {
      player.selectedSubtitleTrack = best(of: added)
    }
  }

  /// The track in the language that the viewer wants, or that the Mac speaks.
  private func best(of tracks: [MediaTrack]) -> MediaTrack? {
    let wanted =
      preferences.subtitleLanguage.isEmpty
      ? Locale.preferredLanguages : [preferences.subtitleLanguage]
    let codes = wanted.map { Locale.Language(identifier: $0).languageCode?.identifier ?? $0 }
    return codes.lazy.compactMap { code in tracks.first { $0.language == code } }.first
      ?? tracks.first { $0.language.isEmpty } ?? tracks.first
  }

  func pickSubtitles() async {
    let item = queue.currentItem?.id
    let panel = NSOpenPanel()
    panel.allowsMultipleSelection = true
    panel.message = "Choose subtitles for “\(title)”."
    if let url, url.isFileURL { panel.directoryURL = url.deletingLastPathComponent() }
    if await panel.begin() == .OK { await addSubtitles(panel.urls, selects: true, to: item) }
  }

  func choose(subtitles track: MediaTrack?, quietly: Bool = false) {
    player.selectedSubtitleTrack = track
    if !quietly {
      notices.show("captions.bubble", track.map(\.name) ?? "Subtitles off", for: .seconds(1.5))
    }
  }

  func toggleSubtitles() {
    if let track = player.selectedSubtitleTrack {
      lastSubtitles = track.id
      choose(subtitles: nil)
    } else if let track = player.subtitleTracks.first(where: { $0.id == lastSubtitles })
      ?? player.subtitleTracks.first
    {
      choose(subtitles: track)
    } else {
      notices.show("captions.bubble", "No subtitles", for: .seconds(1.5))
    }
  }

  func changeSubtitleDelay(by seconds: Double) {
    let delay = ((player.subtitleDelay + seconds) * 10).rounded() / 10
    player.subtitleDelay = delay
    notices.show("captions.bubble", "Subtitle delay \(Self.name(ofDelay: delay))")
  }

  static func name(ofDelay seconds: Double) -> String {
    seconds.formatted(
      .number.precision(.fractionLength(1...2)).sign(strategy: .always(includingZero: false)))
      + " s"
  }

  /// The words of the subtitles on the screen. Nil if there are none, or if they are pictures.
  var subtitleText: String? {
    let text = player.cues.map(\.text).joined(separator: "\n")
    return text.isEmpty ? nil : text
  }

  /// The system shows its translation next to the subtitles.
  func translateSubtitles() {
    guard let subtitleText else { return }
    playsAfterTranslation = isPlaying
    player.pause()
    translated = subtitleText
  }

  func endTranslation() {
    guard translated != nil else { return }
    translated = nil
    if playsAfterTranslation { player.play() }
  }

  /// Nobody watches while the display sleeps or somebody else uses the Mac. Music goes on.
  func pauseUnwatched() {
    if preferences.pausesUnwatched, isPlaying, !isMusic { player.pause() }
  }

  // MARK: Pictures

  /// What stands still, so that somebody can read in it. Nil while the picture moves, and
  /// while it is turned or larger than the window.
  var still: Still? {
    guard preferences.readsText, player.status == .paused || player.status == .ended,
      !scrubbing.isActive,
      player.pictureSize != nil, picture.transform == nil, !player.pictureInPicture.isActive
    else { return nil }
    return Still(item: queue.currentItem?.id, time: player.clock.time)
  }

  func turn(clockwise: Bool) { picture.turn(clockwise) }

  /// Where the whole picture is in the window, as shares of it.
  private var picturePlace: CGRect {
    picture.place(of: player.pictureSize ?? .zero, in: window?.size ?? .zero)
  }

  /// The zoom at which the black bars are gone.
  var fillingZoom: Double {
    let place = picturePlace
    return 1 / max(min(place.width, place.height), 0.01)
  }

  func zoom(
    to zoom: Double, around point: UnitPoint = .center, movedBy way: CGSize = .zero,
    quietly: Bool = false
  ) {
    picture.zoom(to: zoom, around: point, movedBy: way, place: picturePlace)
    guard !quietly else { return }
    let size = picture.zoom.formatted(.percent.precision(.fractionLength(0)))
    notices.show(
      "plus.magnifyingglass", picture.zoom == 1 ? "Whole picture" : "Zoom \(size)")
  }

  /// Move a picture that is larger than the window, by a way in points.
  func movePicture(by way: CGSize) {
    guard let size = window?.size, size.width > 0, size.height > 0 else { return }
    zoom(
      to: picture.zoom,
      movedBy: CGSize(width: way.width / size.width, height: way.height / size.height),
      quietly: true)
  }

  func toggleFilling() {
    picture.fills.toggle()
    notices.show(
      picture.fills ? "arrow.up.left.and.arrow.down.right" : "arrow.down.right.and.arrow.up.left",
      picture.fills ? "Fills the window" : "Whole picture")
  }

  /// Save the picture on the screen as a file.
  func savePicture() async {
    guard let image = await copyOfPicture() else { return }
    do {
      let file = try await PictureFile.write(
        image, name: pictureName, to: preferences.pictureFolder)
      notices.show("camera", "Saved “\(file.lastPathComponent)”", for: .seconds(2))
    } catch {
      problem = Problem(title: "Cannot save the picture", reason: error.localizedDescription)
    }
  }

  private var pictureName: String {
    "\(title) \(Timecode.text(player.currentTime).replacing(":", with: "."))"
  }

  /// Write the picture on the screen for another app. The system removes the file later.
  func pictureToShare() async throws -> URL {
    guard let image = await copyOfPicture() else { throw CocoaError(.fileReadNoPermission) }
    let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
    return try await PictureFile.write(image, name: pictureName, to: folder)
  }

  /// What is on the screen. A protected film gives no picture away.
  private func copyOfPicture() async -> CGImage? {
    let image = await player.snapshot()
    if image == nil { notices.show("camera", "This picture cannot be copied", for: .seconds(2)) }
    return image
  }

  /// The selected words, or the picture if there are none.
  func copy() async {
    guard !selectedWords.isEmpty else { return await copyPicture() }
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(selectedWords, forType: .string)
  }

  func copyPicture() async {
    guard let image = await copyOfPicture() else { return }
    let size = NSSize(width: image.width, height: image.height)
    NSPasteboard.general.clearContents()
    NSPasteboard.general.writeObjects([NSImage(cgImage: image, size: size)])
    notices.show("doc.on.clipboard", "Picture copied", for: .seconds(1.5))
  }

  // MARK: The window

  func toggle(_ panel: Panel) { self.panel = self.panel == panel ? nil : panel }

  /// What the side panel shows first.
  var firstPanel: Panel {
    if queue.items.count > 1 { return .playlist }
    if !chapters.isEmpty { return .chapters }
    return isMusic ? .audio : .video
  }

  func toggleFloating() {
    floats.toggle()
    window?.floatingChanged()
    notices.show(floats ? "pin.fill" : "pin.slash", floats ? "Always on top" : "Not on top")
  }

  func showInFinder() {
    if let url, url.isFileURL { NSWorkspace.shared.activateFileViewerSelecting([url]) }
  }

  // MARK: Keys

  func perform(_ action: KeyAction) {
    switch action {
    case .togglePlayback: togglePlayback()
    case .skip(let forward): skip(forward: forward)
    case .nudge(let forward): skip(forward: forward, by: 5)
    case .step(let forward): step(forward: forward)
    case .toStart: seek(toShare: 0)
    case .toEnd: seek(toShare: 1)
    case .toTenth(let tenth): seek(toShare: Double(tenth) / 10)
    case .volume(let up): changeVolume(by: up ? 0.05 : -0.05)
    case .fullVolume: setVolume(1)
    case .noVolume: setVolume(0)
    case .toggleMute: toggleMute()
    case .faster: changeSpeed(faster: true)
    case .slower: changeSpeed(faster: false)
    case .normalSpeed: setSpeed(1)
    case .toggleSubtitles: toggleSubtitles()
    case .toggleFullScreen: window?.toggleFullScreen()
    case .leave:
      if panel != nil {
        panel = nil
      } else if isFullScreen {
        window?.toggleFullScreen()
      }
    case .nextItem: playNext()
    case .previousItem: playPrevious()
    }
  }
}
