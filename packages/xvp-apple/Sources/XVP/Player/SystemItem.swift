import AVFoundation
import Observation

/// What AVPlayer knows about the film it plays, in the words of this SDK.
@MainActor @Observable final class SystemItem {
  /// How large the picture is shown, after rotation. Nil while there is none.
  private(set) var size: CGSize?
  private(set) var tracks: [MediaTrack] = []
  private(set) var playing: [MediaTrack.Kind: MediaTrack.ID] = [:]
  private(set) var info = MediaInfo()
  @ObservationIgnored private let player: AVPlayer
  @ObservationIgnored private var groups: [MediaTrack.Kind: AVMediaSelectionGroup] = [:]
  @ObservationIgnored private var observers: [NSKeyValueObservation] = []
  @ObservationIgnored private var reading: Task<Void, Never>?
  @ObservationIgnored private var listener: Task<Void, Never>?

  init(player: AVPlayer) {
    self.player = player
    observers = [
      player.observe(\.currentItem, options: .initial) { [weak self] _, _ in
        Task { @MainActor in self?.read() }
      },
      player.observe(\.currentItem?.presentationSize) { [weak self] _, _ in
        Task { @MainActor in self?.measure() }
      },
    ]
    listener = Task { [weak self] in
      let changes = NotificationCenter.default.notifications(
        named: AVPlayerItem.mediaSelectionDidChangeNotification)
      for await _ in changes.map({ _ in }) { self?.readSelection() }
    }
  }

  /// Come back once it is known what there is to choose from.
  func learnTracks() async {
    if tracks.isEmpty { await reading?.value }
  }

  /// Take one of the tracks. For the sound, nil means that the system decides.
  func choose(_ index: Int?, of kind: MediaTrack.Kind) {
    guard let item = player.currentItem, let group = groups[kind] else { return }
    if let index, group.options.indices.contains(index) {
      item.select(group.options[index], in: group)
    } else if kind == .audio {
      item.selectMediaOptionAutomatically(in: group)
    } else if group.allowsEmptySelection {
      item.select(nil, in: group)
    }
    readSelection()
  }

  func close() {
    observers = []
    reading?.cancel()
    listener?.cancel()
  }

  private func measure() {
    let size = player.currentItem?.presentationSize ?? .zero
    let known = size.width > 0 && size.height > 0 ? size : nil
    if self.size != known { self.size = known }
  }

  private func read() {
    reading?.cancel()
    groups = [:]
    tracks = []
    playing = [:]
    info = MediaInfo()
    measure()
    guard let item = player.currentItem else { return }
    reading = Task { [weak self] in
      await self?.readTracks(item)
      await self?.readInfo(item.asset)
    }
  }

  private func readTracks(_ item: AVPlayerItem) async {
    let kinds: [(MediaTrack.Kind, AVMediaCharacteristic)] = [
      (.audio, .audible), (.subtitles, .legible),
    ]
    for (kind, characteristic) in kinds {
      let group = try? await item.asset.loadMediaSelectionGroup(for: characteristic)
      guard !Task.isCancelled else { return }
      guard let group else { continue }
      groups[kind] = group
      tracks += group.options.enumerated().map { index, option in
        var track = MediaTrack(id: .init(kind: kind, index: index))
        track.label = option.displayName
        track.language = option.extendedLanguageTag ?? ""
        track.describesVideo = option.hasMediaCharacteristic(.describesVideoForAccessibility)
        track.isForced = option.hasMediaCharacteristic(.containsOnlyForcedSubtitles)
        track.isTranslation = option.hasMediaCharacteristic(.languageTranslation)
        // The name in HLS. Only the newest systems have a constant for it.
        track.isMachineGenerated = option.hasMediaCharacteristic(
          .init(rawValue: "public.machine-generated"))
        return track
      }
    }
    readSelection()
  }

  private func readSelection() {
    guard let selection = player.currentItem?.currentMediaSelection else { return }
    let playing = groups.compactMapValues { selection.selectedMediaOption(in: $0) }
    var ids: [MediaTrack.Kind: MediaTrack.ID] = [:]
    for (kind, option) in playing {
      ids[kind] = groups[kind]?.options.firstIndex(of: option).map { .init(kind: kind, index: $0) }
    }
    if self.playing != ids { self.playing = ids }
  }

  private func readInfo(_ asset: AVAsset) async {
    let metadata = (try? await asset.load(.commonMetadata)) ?? []
    var info = MediaInfo()
    let names: [(String, AVMetadataIdentifier)] = [
      ("title", .commonIdentifierTitle), ("artist", .commonIdentifierArtist),
      ("album", .commonIdentifierAlbumName),
    ]
    for (name, identifier) in names { info.tags[name] = await text(metadata, identifier) }
    let covers = AVMetadataItem.metadataItems(
      from: metadata, filteredByIdentifier: .commonIdentifierArtwork)
    info.artwork = try? await covers.first?.load(.dataValue)
    let chapters = try? await asset.loadChapterMetadataGroups(
      bestMatchingPreferredLanguages: Locale.preferredLanguages)
    for chapter in chapters ?? [] where chapter.timeRange.end.isNumeric {
      let title = await text(chapter.items, .commonIdentifierTitle)
      info.chapters.append(
        XVPChapter(
          title: title ?? "", start: chapter.timeRange.start.seconds,
          end: chapter.timeRange.end.seconds))
    }
    if !Task.isCancelled { self.info = info }
  }

  private func text(_ items: [AVMetadataItem], _ identifier: AVMetadataIdentifier) async -> String?
  {
    let found = AVMetadataItem.metadataItems(from: items, filteredByIdentifier: identifier)
    return try? await found.first?.load(.stringValue)
  }
}
