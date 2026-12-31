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
    var title: String {
      switch self {
      case .playlist: String(localized: .macPlaylist)
      case .chapters: String(localized: .macChapters)
      case .video: String(localized: .macVideo)
      case .audio: String(localized: .macAudio)
      case .subtitles: String(localized: .macSubtitles)
      }
    }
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
  var forwardSkips = 0
  var backwardSkips = 0
  let chrome = Chrome()
  let monitor = PlaybackMonitor()
  private let chapterPictures = NSCache<NSNumber, ChapterPicture>()
  var showsStatistics = false
  var isMiniPlayer = false
  var menuBarTitle: String {
    isPrivate ? String(localized: .macPrivateWindow) : player.info.title ?? title
  }
  let dialogue = Dialogue()
  var asksForCaptionURL = false
  var downloadingCaptions = false
  let notices = Notices()
  let preferences: Preferences
  @ObservationIgnored let history: History

  let isPrivate: Bool
  var mayRemember: Bool { !isPrivate && preferences.remembersHistory }
  var skipNextAdvance = false
  private(set) var sleep: Sleep?
  @ObservationIgnored private var sleepTask: Task<Void, Never>?
  @ObservationIgnored private var hasEnded = false
  var skipInitialResume = false
  var panel: Panel?
  var wantsLineSearch = false
  var picture = PictureSettings()
  var problem: Problem?
  var asksForTime = false
  var showsFrames = false
  var frameIndex: FrameIndex?
  var pendingMarker: PendingMarker?
  @ObservationIgnored private(set) var playlistID = UUID()
  /// The subtitles that the viewer wants to have translated.
  var translated: String?
  @ObservationIgnored var playsAfterTranslation = false
  /// What the viewer selected in the picture.
  @ObservationIgnored var selectedWords = ""
  /// Where the loop begins, while nobody said where it ends.
  var loopStart: TimeInterval?
  /// Where the film went on from the last time. Nil once the viewer knows.
  var resumedAt: TimeInterval?
  /// Whether the window fills the screen. The window says so.
  var isFullScreen = false
  /// Whether the window stays above all others.
  var floats = false
  /// Where the controls are in the window, so that subtitles stay above them.
  var controlsFrame: CGRect?

  @ObservationIgnored weak var window: PlayerWindowController?
  @ObservationIgnored private(set) var openingURL: URL?
  @ObservationIgnored private var opening: Task<Void, Never>?
  @ObservationIgnored private var watch: Task<Void, Never>?
  /// The item that has begun, so that its files and its cover were looked for.
  @ObservationIgnored private var begun: PlaybackQueue.Item.ID?
  @ObservationIgnored var lastSubtitles: (primary: MediaTrack.ID, secondary: MediaTrack.ID?)?
  @ObservationIgnored var isStepping = false
  /// How the film played before somebody held the button to go fast.
  @ObservationIgnored var calm: (rate: Double, isPlaying: Bool)?
  @ObservationIgnored private var place: Place?
  /// The last volume that could be heard, for whoever turns the sound on again.
  @ObservationIgnored var lastVolume: Double
  /// The film that has no picture for the system yet.
  @ObservationIgnored private var lacksPoster: PlaybackQueue.Item.ID?
  /// For how many seconds the film played without a stop.
  @ObservationIgnored private var calmSeconds = 0
  /// The files with subtitles that the viewer added to this item.
  @ObservationIgnored var ownSubtitles: [URL] = []
  /// The files with subtitles that came together with the film that opens now.
  @ObservationIgnored private var arriving: [URL] = []
  /// What the player has of these files, and of those that were next to the film.
  @ObservationIgnored var localDelays: [String: TimeInterval] = [:]
  @ObservationIgnored var fromFiles: [URL: MediaTrack.ID] = [:]

  /// The items of the playlist that nobody asked for, because they were next to the film.
  private var found: Set<PlaybackQueue.Item.ID> = []

  /// Whether a live stream keeps enough of what was on to go back to. Nil until it plays.
  private(set) var keepsPast: Bool?
  /// A live stream with less before the place of the viewer needs no timeline, in seconds.
  /// The web player has the same rule.
  private static let leastPast: TimeInterval = 20

  init(preferences: Preferences = .shared, history: History = .shared, isPrivate: Bool = false) {
    self.isPrivate = isPrivate
    let player = Player()
    self.player = player
    self.preferences = preferences
    self.history = history
    queue = PlaybackQueue(player: player)
    scrubbing = Scrubbing(player: player)
    chapterPictures.countLimit = 64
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
    follow(self) {
      $0.player.cues
    } _: { session, cues in
      guard session.player.searchableCues.isEmpty, !session.player.isLive else { return }
      session.dialogue.record(cues, track: session.player.selectedSubtitleTrack?.id)
    }
    follow(self) {
      $0.player.selectedSubtitleTrack?.id
    } _: { session, id in
      session.restoreDelay(secondary: false)
      session.dialogue.record(
        session.player.searchableCues.isEmpty ? session.player.cues : [], track: id)
    }
    follow(self) {
      $0.player.secondarySubtitleTrack?.id
    } _: { session, _ in
      session.restoreDelay(secondary: true)
    }
    var wasSeeking = false
    follow(self) {
      $0.chapterTimer
    } _: { session, timer in
      if timer == .reached {
        if wasSeeking {
          session.moveChapterTimer(to: session.player.clock.time)
        } else {
          session.pauseForSleep()
        }
      }
      wasSeeking = timer == .seeking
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
    sleepTask?.cancel()
    watch?.cancel()
    opening?.cancel()
  }

  // MARK: What it plays

  var url: URL? { queue.currentItem?.source.url }

  /// The name of the file or the address. The window shows it.
  var title: String {
    if isPrivate { return String(localized: .macPrivateWindow) }
    return queue.currentItem?.nowPlaying?.title ?? String(localized: .macXvp)
  }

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
    openingURL = media.count == 1 && queue.items.isEmpty ? media[0] : nil
    opening = Task {
      if media.count == 1, SavedPlayback.recognizes(media[0]) {
        do {
          let saved = try await SavedPlayback.read(media[0])
          guard !Task.isCancelled else { return }
          arriving = subtitles
          var restored = items(saved.files.map { ($0, nil) })
          restored[saved.index].options.start = saved.position
          play(restored, index: saved.index)
        } catch {
          guard !Task.isCancelled else { return }
          let problem = Problem(
            title: String(localized: .macDropError), reason: String(localized: .macInvalidSession))
          if queue.items.isEmpty {
            Windows.shared.giveUp(self, because: problem)
          } else {
            self.problem = problem
          }
        }
        return
      }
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
        title: String(localized: .macNothingToPlay),
        reason: String(localized: .macThereAreNoFilmsAndNoSongs(name)))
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
    guard sleep?.stopsThisItem != true, !skipNextAdvance, preferences.playsNext, !scrubbing.isActive
    else { return false }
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
      notices.show(
        "text.badge.plus",
        count == 1
          ? String(localized: .macAddedToPlaylist) : String(localized: .macAddedFiles(count)))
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
    let positions = preferences.resumes && mayRemember ? history.positions : [:]
    return files.map { url, title in
      options.processing.allowsExtendedAudioDelay = url.isFileURL
      options.start = skipInitialResume ? nil : positions[url]
      return PlaybackQueue.Item(
        MediaSource(url), options: options,
        nowPlaying: NowPlaying(
          title: isPrivate
            ? String(localized: .macPrivateWindow) : (title ?? MediaAddress.title(url))))
    }
  }

  private func play(_ items: [PlaybackQueue.Item], index: Int = 0) {
    playlistID = UUID()
    found = []
    skipInitialResume = false
    queue.items = items
    if items.indices.contains(index) { play(items[index].id) }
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
    player.play()
  }

  func chapterPicture(at start: TimeInterval) -> ChapterPicture? {
    guard preferences.showsPosters, permitsPreview(at: start), let url, url.isFileURL, !isMusic
    else { return nil }
    let key = NSNumber(value: start)
    let frame = PreviewFrame(url: url, time: start)
    if let picture = chapterPictures.object(forKey: key), picture.frame == frame { return picture }
    let picture = ChapterPicture(frame)
    chapterPictures.setObject(picture, forKey: key)
    return picture
  }

  /// The window closes.
  func close() {
    setSleep(nil)
    scrubbing.cancel()
    savePlace()
    opening?.cancel()
    chapterPictures.removeAllObjects()
    watch?.cancel()
    if player.pictureInPicture.isActive { player.pictureInPicture.stop() }
    player.close()
  }

  // MARK: What follows

  private func itemChanged(_ id: PlaybackQueue.Item.ID?) {
    // The system goes to another film without asking here first.
    leavePlace()
    scrubbing.cancel()
    scrubbing.previous = nil
    monitor.reset()
    chapterPictures.removeAllObjects()
    showsFrames = false
    frameIndex = nil
    if sleep?.stopsThisItem == true { setSleep(nil) }
    wantsLineSearch = false
    pendingMarker = nil
    dialogue.record([], track: nil)
    begun = nil
    lacksPoster = nil
    keepsPast = nil
    lastSubtitles = nil
    ownSubtitles = []
    fromFiles = [:]
    localDelays = [:]
    player.subtitleDelay = 0
    player.secondarySubtitleDelay = 0
    loopStart = nil
    picture = PictureSettings()
    guard let item = queue.currentItem else { return }
    openingURL = nil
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
      if hasEnded { skipNextAdvance = false }
      hasEnded = false
      guard let id = queue.currentItem?.id, begun != id else { return }
      begun = id
      Task { await itemBegan(id) }
    case .ended:
      hasEnded = true
      if sleep?.stopsThisItem == true {
        skipNextAdvance = true
        setSleep(nil)
      }
      leavePlace()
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
    skipNextAdvance = false
    if mayRemember, let url { history.open(url, title: title) }
    restoreDelay(secondary: false)
    restoreDelay(secondary: true)
    if mayRemember, let url, url.isFileURL {
      // The old one is from another place in the film.
      Posters.shared.forget(url)
      NSDocumentController.shared.noteNewRecentDocumentURL(url)
      if let bookmark = await MediaFiles.bookmark(of: url) {
        if mayRemember { history.remember(bookmark, of: url) }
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
    guard mayRemember, preferences.showsPosters, !isMusic, player.nowPlaying?.artwork == nil else {
      return
    }
    guard !preferences.hidesSpoilers else { return }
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
    guard mayRemember, preferences.showsPosters, !preferences.hidesSpoilers, begun == id,
      player.isPlaying || !othersPlay
    else {
      return
    }
    player.nowPlaying?.artwork = image
  }

  /// Tell the system who sings, and show the cover.
  private func describe(_ id: PlaybackQueue.Item.ID) {
    guard !isPrivate, isMusic, let index = queue.items.firstIndex(where: { $0.id == id }) else {
      return
    }
    let info = player.info
    var shown = NowPlaying(title: info.title ?? title)
    shown.artist = info.tags["artist"]
    shown.album = info.tags["album"]
    if mayRemember, preferences.showsPosters {
      shown.artwork = info.artwork.flatMap { NSImage(data: $0) }?
        .cgImage(forProposedRect: nil, context: nil, hints: nil)
    }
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
    guard mayRemember else { return }
    history.keep(
      place.url, position: place.time, duration: place.duration, isSound: place.isSound)
  }

  /// The viewer leaves this item, and the playlist goes on from here when it comes back. While
  /// it plays, a change of its item would only draw the list again.
  private func leavePlace() {
    savePlace()
    guard let place else { return }
    self.place = nil
    guard mayRemember, preferences.resumes,
      let index = queue.items.firstIndex(where: { $0.source.url == place.url })
    else { return }
    let start = history.position(of: place.url)
    if queue.items[index].options.start != start { queue.items[index].options.start = start }
  }

  /// Nobody watches while the display sleeps or somebody else uses the Mac. Music goes on.
  func pauseUnwatched() {
    let pauses = preferences.pausesUnwatched && !isMusic
    scrubbing.end(resuming: !pauses)
    if pauses, player.isPlaying { player.pause() }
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
    notices.show(
      floats ? "pin.fill" : "pin.slash",
      floats ? String(localized: .macAlwaysOnTop) : String(localized: .macNotOnTop))
  }

  func showInFinder() {
    if let url, url.isFileURL { NSWorkspace.shared.activateFileViewerSelecting([url]) }
  }

}

extension Session {
  enum Sleep: Equatable {
    case deadline(Date)
    case chapter(TimeInterval)
    case item

    static func after(_ seconds: TimeInterval) -> Sleep {
      .deadline(Date.now.addingTimeInterval(seconds))
    }

    var stopsThisItem: Bool {
      if case .deadline = self { return false }
      return true
    }
  }

  // Repeating the file or a line could keep a chapter or item timer from ever firing.
  var canRepeatItem: Bool { sleep?.stopsThisItem != true }

  func setSleep(_ choice: Sleep?) {
    sleepTask?.cancel()
    sleepTask = nil
    sleep = choice
    if !canRepeatItem {
      loopStart = nil
      if queue.repetition == .one { queue.repetition = .off }
      player.repeatedSection = nil
    }
    queue.advancesAutomatically = goesOn
    guard case .deadline(let date) = choice else { return }
    sleepTask = Task { [weak self] in
      try? await Task.sleep(for: .seconds(max(0, date.timeIntervalSinceNow)))
      if !Task.isCancelled { self?.pauseForSleep() }
    }
  }

  // A second jump can arrive before observation sees the first seek finish.
  func moveChapterTimer(to target: TimeInterval?) {
    guard let target, case .chapter(let end) = sleep, target >= end else { return }
    let chapter = player.info.chapter(at: target)
    setSleep(chapter.map { .chapter($0.end) } ?? .item)
  }

  private enum ChapterTimer { case off, seeking, waiting, reached }

  private var chapterTimer: ChapterTimer {
    guard case .chapter(let end) = sleep else { return .off }
    if scrubbing.isActive || player.seekTarget != nil { return .seeking }
    guard player.clock.time >= end else { return .waiting }
    // Clearing the timer as the last frame arrives can start the next item.
    if let duration = player.duration, duration - end < 1, (chapters.last?.start ?? 0) < end {
      return .waiting
    }
    return .reached
  }

  private func pauseForSleep() {
    window?.cancelDockResume()
    scrubbing.end(resuming: false)
    player.pause()
    setSleep(nil)
  }

  var secondsUntilSleep: TimeInterval? {
    guard let sleep else { return nil }
    switch sleep {
    case .deadline(let date): return max(0, date.timeIntervalSinceNow.rounded(.up))
    case .chapter(let end): return max(0, end - player.currentTime)
    case .item: return max(0, (player.duration ?? 0) - player.currentTime)
    }
  }
}
