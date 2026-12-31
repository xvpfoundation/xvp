import AppKit
import XVP

extension Session {
  private func language(ofSubtitles file: URL) -> String {
    url.flatMap { MediaLibrary.language(ofSubtitles: file, for: $0) } ?? ""
  }

  /// A file read for one item must never add a track to the next.
  func addSubtitles(
    _ files: [URL], selects: Bool, to item: PlaybackQueue.Item.ID? = nil
  ) async {
    let item = item ?? queue.currentItem?.id
    guard !files.isEmpty, item == queue.currentItem?.id else { return }
    if selects { ownSubtitles += files.filter { !ownSubtitles.contains($0) } }
    var added: [MediaTrack] = []
    for file in files {
      if let id = fromFiles[file],
        let existing = player.subtitleTracks.first(where: { $0.id == id })
      {
        added.append(existing)
        continue
      }
      do {
        let data = try await MediaFiles.read(file)
        guard item == queue.currentItem?.id else { return }
        let language = language(ofSubtitles: file)
        // Use the file name to distinguish tracks in the same language.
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
        // Only report errors for files the viewer chose.
        guard selects else { continue }
        ownSubtitles.removeAll { $0 == file }
        problem = Problem(
          title: String(localized: .macCannotAdd(file.lastPathComponent)),
          reason: (error as? PlaybackError)?.macDescription ?? error.localizedDescription)
      }
    }
    guard item == queue.currentItem?.id else { return }
    if selects, let track = added.first {
      choose(subtitles: track, quietly: true)
      notices.show(
        "checkmark.circle.fill", String(localized: .macSubtitlesAdded), for: .seconds(1.7))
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
    panel.message = String(localized: .macChooseSubtitlesFor(title))
    if let url, url.isFileURL { panel.directoryURL = url.deletingLastPathComponent() }
    if await panel.begin() == .OK { await addSubtitles(panel.urls, selects: true, to: item) }
  }

  func choose(subtitles track: MediaTrack?, quietly: Bool = false) {
    player.selectedSubtitleTrack = track
    if !quietly {
      notices.show(
        "captions.bubble",
        track.map { $0.title(in: player.subtitleTracks) } ?? String(localized: .macSubtitlesOff),
        for: .seconds(1.5))
    }
  }

  func toggleSubtitles() {
    if let track = player.selectedSubtitleTrack {
      lastSubtitles = (track.id, player.secondarySubtitleTrack?.id)
      choose(subtitles: nil)
    } else if let track = player.subtitleTracks.first(where: { $0.id == lastSubtitles?.primary })
      ?? player.subtitleTracks.first
    {
      choose(subtitles: track)
      if let other = lastSubtitles?.secondary {
        player.secondarySubtitleTrack = player.availableSecondarySubtitles.first { $0.id == other }
      }
    } else {
      notices.show("captions.bubble", String(localized: .macNoSubtitles), for: .seconds(1.5))
    }
  }

  private func delayKey(secondary: Bool) -> String? {
    guard let track = secondary ? player.secondarySubtitleTrack : player.selectedSubtitleTrack
    else { return nil }
    if let file = fromFiles.first(where: { $0.value == track.id })?.key {
      return file.fingerprint
    }
    guard let index = player.subtitleTracks.firstIndex(where: { $0.id == track.id }) else {
      return nil
    }
    return "\(index).\(track.language).\(track.codec).\(track.label.prefix(128))"
  }

  func restoreDelay(secondary: Bool) {
    let delay =
      delayKey(secondary: secondary).flatMap { key -> Double? in
        if let value = localDelays[key] { return value }
        guard mayRemember, let url else { return nil }
        return history[url]?.delays?[key]
      } ?? 0
    if secondary {
      if player.secondarySubtitleDelay != delay { player.secondarySubtitleDelay = delay }
    } else if player.subtitleDelay != delay {
      player.subtitleDelay = delay
    }
  }

  func setDelay(_ delay: TimeInterval, secondary: Bool = false) {
    guard delay.isFinite else { return }
    if secondary { player.secondarySubtitleDelay = delay } else { player.subtitleDelay = delay }
    guard let key = delayKey(secondary: secondary) else { return }
    localDelays[key] = delay
    if mayRemember, let url { history.rememberDelay(delay, for: key, in: url) }
  }

  func changeSubtitleDelay(by seconds: Double) {
    let delay = ((player.subtitleDelay + seconds) * 10).rounded() / 10
    setDelay(delay)
    notices.show("captions.bubble", String(localized: .macSubtitleDelay(Self.name(ofDelay: delay))))
  }

  static func name(ofDelay seconds: Double) -> String {
    seconds.formatted(
      .number.precision(.fractionLength(1...2)).sign(strategy: .always(includingZero: false)))
      + String(localized: .macSecondsUnit)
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
}
