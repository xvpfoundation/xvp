import Foundation
import Observation
import SwiftUI
import XVP

/// What the viewer chose in the settings.
@Observable final class Preferences {
  /// What a click on the picture does.
  enum Click: String, CaseIterable { case controls, playback, nothing }

  static let shared = Preferences()

  var remembersHistory: Bool { didSet { store.set(remembersHistory, forKey: "history") } }
  var showsPosters: Bool { didSet { store.set(showsPosters, forKey: "posters") } }
  var equalizers: [String: [Int8]] { didSet { save(equalizers, "equalizers") } }
  var keys: KeyBindings { didSet { save(keys, "keys") } }
  var tools: Set<PlaybackTool> { didSet { save(tools, "playbackTools") } }
  var hidesSpoilers: Bool { didSet { store.set(hidesSpoilers, forKey: "hidesSpoilers") } }
  var showsUpNext: Bool { didSet { store.set(showsUpNext, forKey: "upNext") } }

  // MARK: General

  var opensInNewWindow: Bool { didSet { store.set(opensInNewWindow, forKey: "newWindow") } }
  var addsNeighbors: Bool { didSet { store.set(addsNeighbors, forKey: "neighbors") } }
  var resumes: Bool { didSet { store.set(resumes, forKey: "resumes") } }
  var quitsWithLastWindow: Bool { didSet { store.set(quitsWithLastWindow, forKey: "quits") } }
  /// Where pictures of a film go.
  var pictureFolder: URL { didSet { store.set(pictureFolder.path, forKey: "pictureFolder") } }

  // MARK: Playback

  var startsInFullScreen: Bool { didSet { store.set(startsInFullScreen, forKey: "fullScreen") } }
  var pausesInDock: Bool { didSet { store.set(pausesInDock, forKey: "pausesInDock") } }
  /// Whether films stop when the display sleeps or somebody else uses the Mac.
  var pausesUnwatched: Bool {
    didSet { store.set(pausesUnwatched, forKey: "pausesUnwatched") }
  }
  var playsNext: Bool { didSet { store.set(playsNext, forKey: "playsNext") } }
  /// Whether the words in a paused picture can be selected.
  var readsText: Bool { didSet { store.set(readsText, forKey: "readsText") } }
  /// How far the skip buttons and the keys J and L go, in seconds.
  var skip: Int { didSet { store.set(skip, forKey: "skip") } }
  /// The language to hear as a tag, or empty for the one that the film prefers.
  var audioLanguage: String { didSet { store.set(audioLanguage, forKey: "audioLanguage") } }

  // MARK: Subtitles

  var findsSubtitles: Bool { didSet { store.set(findsSubtitles, forKey: "findsSubtitles") } }
  static let noSubtitles = "off"
  /// The language of subtitles to show, empty for what the system says, or ``noSubtitles``.
  var subtitleLanguage: String {
    didSet { store.set(subtitleLanguage, forKey: "subtitleLanguage") }
  }
  var subtitles: SubtitleLook { didSet { save(subtitles, "subtitleLook") } }

  // MARK: Controls

  var click: Click { didSet { store.set(click.rawValue, forKey: "click") } }
  var scrollsVolume: Bool { didSet { store.set(scrollsVolume, forKey: "scrollsVolume") } }
  var scrollsTime: Bool { didSet { store.set(scrollsTime, forKey: "scrollsTime") } }
  /// Whether the trackpad taps the finger at places that matter.
  var givesTaps: Bool { didSet { store.set(givesTaps, forKey: "givesTaps") } }

  // MARK: What the player remembers by itself

  var volume: Double { didSet { store.set(volume, forKey: "volume") } }
  var showsRemaining: Bool { didSet { store.set(showsRemaining, forKey: "showsRemaining") } }
  /// Where the controls are, as a share of the room that they have.
  var controllerPlace: CGPoint { didSet { save(controllerPlace, "controllerPlace") } }

  static let controllerHome = CGPoint(x: 0.5, y: 0.94)

  private let store: UserDefaults

  init(store: UserDefaults = .standard) {
    self.store = store
    store.register(defaults: [
      "history": true, "posters": true, "upNext": true,
      "newWindow": true, "neighbors": true, "resumes": true,
      "playsNext": true, "pausesUnwatched": true, "readsText": true, "skip": 10,
      "findsSubtitles": true,
      "scrollsVolume": true,
      "scrollsTime": true, "givesTaps": true, "volume": 1.0, "showsRemaining": true,
    ])
    remembersHistory = store.bool(forKey: "history")
    showsPosters = store.bool(forKey: "posters")
    equalizers = Self.read("equalizers", from: store) ?? [:]
    keys = Self.read("keys", from: store) ?? KeyBindings()
    tools = Self.read("playbackTools", from: store) ?? Set(PlaybackTool.allCases)
    hidesSpoilers = store.bool(forKey: "hidesSpoilers")
    showsUpNext = store.bool(forKey: "upNext")
    opensInNewWindow = store.bool(forKey: "newWindow")
    addsNeighbors = store.bool(forKey: "neighbors")
    resumes = store.bool(forKey: "resumes")
    quitsWithLastWindow = store.bool(forKey: "quits")
    pictureFolder =
      store.string(forKey: "pictureFolder").map { URL(filePath: $0, directoryHint: .isDirectory) }
      ?? .picturesDirectory
    startsInFullScreen = store.bool(forKey: "fullScreen")
    pausesInDock = store.bool(forKey: "pausesInDock")
    playsNext = store.bool(forKey: "playsNext")
    pausesUnwatched = store.bool(forKey: "pausesUnwatched")
    readsText = store.bool(forKey: "readsText")
    skip = Self.skips.contains(store.integer(forKey: "skip")) ? store.integer(forKey: "skip") : 10
    audioLanguage = store.string(forKey: "audioLanguage") ?? ""
    findsSubtitles = store.bool(forKey: "findsSubtitles")
    subtitleLanguage = store.string(forKey: "subtitleLanguage") ?? ""
    subtitles = Self.read("subtitleLook", from: store) ?? SubtitleLook()
    click = store.string(forKey: "click").flatMap(Click.init) ?? .controls
    scrollsVolume = store.bool(forKey: "scrollsVolume")
    scrollsTime = store.bool(forKey: "scrollsTime")
    givesTaps = store.bool(forKey: "givesTaps")
    volume = min(max(store.double(forKey: "volume"), 0), 1)
    showsRemaining = store.bool(forKey: "showsRemaining")
    controllerPlace = Self.read("controllerPlace", from: store) ?? Self.controllerHome
  }

  /// The system has a symbol for each of these.
  static let skips = [5, 10, 15, 30]

  private func save(_ value: some Encodable, _ key: String) {
    store.set(try? JSONEncoder().encode(value), forKey: key)
  }

  func validPreset(_ name: String, replacing old: String?) -> Bool {
    let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
    let builtIn = [
      String(localized: .macOff), String(localized: .macCustom),
      String(localized: .macClearVoices), String(localized: .macMoreBass),
    ]
    return (1...40).contains(name.count) && !name.contains(where: \.isNewline)
      && !(builtIn + equalizers.keys.filter { $0 != old }).contains {
        $0.localizedCaseInsensitiveCompare(name) == .orderedSame
      }
  }

  func saveEqualizer(_ name: String, gains: [Int8], replacing old: String? = nil) {
    guard validPreset(name, replacing: old), XVPEqualizer(gains: gains) != nil else { return }
    var next = equalizers
    if let old { next[old] = nil }
    next[name.trimmingCharacters(in: .whitespacesAndNewlines)] = gains
    equalizers = next
  }

  private static func read<Value: Decodable>(_ key: String, from store: UserDefaults) -> Value? {
    store.data(forKey: key).flatMap { try? JSONDecoder().decode(Value.self, from: $0) }
  }
}

/// How the player draws subtitles.
nonisolated struct SubtitleLook: Codable, Equatable {
  enum Tint: String, Codable, CaseIterable { case white, yellow, cyan, green }
  enum Edge: String, Codable, CaseIterable { case outline, shadow, box }

  /// The settings of the system for captions decide about the color and the edge.
  var followsSystem = false
  /// 1 is the size that suits most films.
  var size = 1.0
  var tint = Tint.white
  var edge = Edge.outline
  /// How far the lines are above the bottom, as a share of the picture.
  var height = 0.04

  static let sizes = 0.5...2.5
  static let heights = 0.02...0.5
}
