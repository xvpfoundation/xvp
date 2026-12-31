import AppKit
import Observation
import UniformTypeIdentifiers

nonisolated struct PlayerFormat: Identifiable, Sendable {
  enum Group: CaseIterable, Sendable {
    case video, audio, playlists, subtitles

    var extensions: [String] {
      let names =
        switch self {
        case .video:
          "mp4 mkv mov avi webm 3gp asf divx dv f4v flv m2ts m2v m4v mk3d mpeg mpg mts mxf nut ogm ogv qt rm rmvb ts vob wmv y4m"
        case .audio:
          "mp3 m4a flac wav aac ac3 aif aifc aiff amr ape caf eac3 m4b mka mp2 oga ogg opus tta wma wv"
        case .playlists: "m3u pls"
        case .subtitles:
          "srt vtt ass ssa sup aqt dfxp dks jss mpl mpl2 mpsub pjs rt sami sbv scc smi sub ttml"
        }
      return names.split(separator: " ").map(String.init)
    }

    var examples: String {
      let files = PlayerFormat.all.filter { $0.group == self }
      if self == .playlists { return files.map(\.name).joined(separator: ", ") }
      return files.prefix(5).compactMap { $0.extensions.first?.uppercased() }.joined(
        separator: ", ")
    }

    func accepts(_ type: UTType) -> Bool {
      guard type != .movie, type != .video, type != .audio else { return false }
      guard !type.isDynamic else { return true }
      switch self {
      case .video:
        return type.conforms(to: .movie) || type.conforms(to: .video)
          || type.identifier == "com.microsoft.advanced-systems-format"
      case .audio: return type.conforms(to: .audio)
      case .playlists:
        return ["public.m3u-playlist", "public.pls-playlist"].contains(type.identifier)
      case .subtitles:
        return [
          "org.w3.webvtt", "com.scenarist.closed-caption", "org.matroska.srt",
          "org.subrip.srt", "public.subtitle", "org.w3.ttml",
        ].contains(type.identifier)
      }
    }
  }

  let type: UTType
  let group: Group
  var extensions: [String]
  var id: String { type.identifier }
  var name: String {
    let extra = type.tags[.filenameExtension, default: []].filter { !extensions.contains($0) }
    return (extensions + extra).joined(separator: ", ").uppercased()
  }

  static let all: [Self] = {
    var formats: [Self] = []
    for group in Group.allCases {
      for ext in group.extensions {
        // A .ts file can also be TypeScript. Never claim the other types sharing a suffix.
        let type =
          ext == "ts" ? UTType("public.mpeg-2-transport-stream") : UTType(filenameExtension: ext)
        guard let type, group.accepts(type) else { continue }
        if let index = formats.firstIndex(where: { $0.type == type }) {
          formats[index].extensions.append(ext)
        } else {
          formats.append(Self(type: type, group: group, extensions: [ext]))
        }
      }
    }
    return formats
  }()
}

@Observable final class DefaultPlayers {
  typealias Format = PlayerFormat

  let app: URL
  private let store: UserDefaults
  private let lookup: @Sendable (UTType) -> URL?
  private let change: (URL, UTType) async throws -> Void
  private(set) var current: [String: URL] = [:]
  private(set) var pending: [String: URL] = [:]
  private(set) var ready = false
  private(set) var applying: Format?
  private(set) var stopped = false
  var failure: Format?
  private var generation = 0

  init(
    app: URL = Bundle.main.bundleURL, store: UserDefaults = .standard,
    lookup: @escaping @Sendable (UTType) -> URL? = {
      NSWorkspace.shared.urlForApplication(toOpen: $0)
    },
    change: @escaping (URL, UTType) async throws -> Void = {
      try await NSWorkspace.shared.setDefaultApplication(at: $0, toOpen: $1)
    }
  ) {
    self.app = app
    self.store = store
    self.lookup = lookup
    self.change = change
  }

  private func same(_ lhs: URL?, _ rhs: URL?) -> Bool {
    if lhs == rhs { return true }
    guard let lhs, let rhs, let id = Bundle(url: lhs)?.bundleIdentifier else { return false }
    return id == Bundle(url: rhs)?.bundleIdentifier
  }

  func usesXVP(_ format: Format) -> Bool { current[format.id] == app }

  func select(_ target: URL?, for format: Format) {
    guard applying == nil, ready else { return }
    pending[format.id] = same(target, current[format.id]) ? nil : target
  }

  func selectMedia() {
    for format in Format.all where format.group != .subtitles { select(app, for: format) }
  }

  static func name(_ url: URL) -> String {
    FileManager.default.displayName(atPath: url.path).replacing(/\.app$/, with: "")
  }

  private func key(_ format: Format) -> String { "previousPlayer." + format.id }

  func isPrevious(_ url: URL, for format: Format) -> Bool {
    guard let id = store.string(forKey: key(format)) else { return false }
    return Bundle(url: url)?.bundleIdentifier == id
  }

  func alternatives(_ format: Format) -> [URL] {
    var seen = Set<String>()
    let previous = store.string(forKey: key(format))
    let apps = NSWorkspace.shared.urlsForApplications(toOpen: format.type).filter { url in
      guard !same(url, app), let id = Bundle(url: url)?.bundleIdentifier else { return false }
      return seen.insert(id).inserted
    }
    return apps.sorted { a, b in
      if let previous {
        if Bundle(url: a)?.bundleIdentifier == previous { return true }
        if Bundle(url: b)?.bundleIdentifier == previous { return false }
      }
      return Self.name(a).localizedStandardCompare(Self.name(b)) == .orderedAscending
    }
  }

  @concurrent private static func read(_ lookup: @Sendable (UTType) -> URL?) async -> [String: URL]
  {
    var result: [String: URL] = [:]
    for format in Format.all {
      if Task.isCancelled { break }
      result[format.id] = lookup(format.type)
    }
    return result
  }

  func refresh() async {
    guard applying == nil else { return }
    generation += 1
    let token = generation
    var found = await Self.read(lookup)
    guard !Task.isCancelled, token == generation else { return }
    for format in Format.all {
      if same(found[format.id], app) { found[format.id] = app }
      if current[format.id] != found[format.id] { pending[format.id] = nil }
    }
    current = found
    ready = true
  }

  func stop() { stopped = true }

  func apply() async {
    guard applying == nil, ready else { return }
    generation += 1
    stopped = false
    failure = nil
    defer { applying = nil }
    for format in Format.all {
      guard !stopped, !Task.isCancelled else { break }
      guard let target = pending[format.id] else { continue }
      let before = lookup(format.type)
      guard same(before, current[format.id]) else {
        failure = format
        break
      }
      applying = format
      // macOS may ask for consent separately for each type.
      do {
        try await change(target, format.type)
      } catch {
        failure = format
        break
      }
      guard same(lookup(format.type), target) else {
        failure = format
        break
      }
      let oldID = target == app ? before.flatMap { Bundle(url: $0)?.bundleIdentifier } : nil
      store.set(oldID, forKey: key(format))
      current[format.id] = target
      pending[format.id] = nil
      store.set(true, forKey: "choseDefaultPlayer")
    }
  }
}
