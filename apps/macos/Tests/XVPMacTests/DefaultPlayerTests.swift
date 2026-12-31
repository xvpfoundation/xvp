import AppKit
import Synchronization
import Testing
import UniformTypeIdentifiers
import XVP

@testable import MacUI

struct DefaultPlayerTests {
  @Test func formatsUseSpecificTypesOnlyOnce() throws {
    let formats = PlayerFormat.all
    #expect(Set(formats.map(\.id)).count == formats.count)
    let mov = try #require(formats.first { $0.extensions.contains("mov") })
    #expect(mov.extensions.contains("qt"))
    #expect(formats.contains { $0.extensions.contains("mp4") && $0.group == .video })
    let stream = try #require(formats.first { $0.extensions.contains("ts") })
    #expect(stream.type.identifier == "public.mpeg-2-transport-stream")
    #expect(!PlayerFormat.Group.video.accepts(.movie))
    #expect(!PlayerFormat.Group.audio.accepts(.audio))
    for format in formats {
      #expect(![UTType.folder, .data, .movie, .audio, .text].contains(format.type))
      #expect(format.type.identifier != "com.microsoft.typescript")
      let kind: MediaLibrary.Kind =
        switch format.group {
        case .video: .video
        case .audio: .audio
        case .playlists: .playlist
        case .subtitles: .subtitles
        }
      for ext in format.extensions {
        #expect(ext != "psb")
        #expect(MediaLibrary.kind(of: URL(filePath: "file." + ext)) == kind)
      }
    }
  }

  @Test func applyingMediaLeavesSubtitlesAloneAndCanBeReversed() async throws {
    let old = URL(filePath: "/System/Applications/QuickTime Player.app")
    let storeName = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: storeName))
    defer { store.removePersistentDomain(forName: storeName) }
    let defaults = Mutex<[String: URL]>([:])
    var writes: [String] = []
    let players = DefaultPlayers(
      store: store,
      lookup: { type in defaults.withLock { $0[type.identifier] ?? old } },
      change: { url, type in
        writes.append(type.identifier)
        await Task.yield()
        defaults.withLock { $0[type.identifier] = url }
      })
    await players.refresh()
    for _ in 0..<100 { players.selectMedia() }
    let media = PlayerFormat.all.filter { $0.group != .subtitles }
    #expect(players.pending.count == media.count)
    #expect(writes.isEmpty)
    await players.apply()
    #expect(players.failure == nil && players.pending.isEmpty)
    #expect(writes == media.map(\.id))
    players.selectMedia()
    #expect(players.pending.isEmpty)
    let movie = try #require(media.first)
    #expect(players.isPrevious(old, for: movie))
    players.select(old, for: movie)
    await players.apply()
    #expect(!players.usesXVP(movie) && !players.isPrevious(old, for: movie))
  }

  @Test func refusalStopsBeforeAnotherPromptAndRespectsChangesInFinder() async throws {
    var requests = 0
    let current = Mutex<URL?>(nil)
    let players = DefaultPlayers(
      lookup: { _ in current.withLock { $0 } },
      change: { _, _ in
        requests += 1
        throw CancellationError()
      })
    await players.refresh()
    players.selectMedia()
    await players.apply()
    #expect(requests == 1 && players.failure != nil)
    current.withLock { $0 = URL(filePath: "/Another Player.app") }
    await players.apply()
    #expect(requests == 1)
    await players.refresh()
    #expect(players.pending.isEmpty)
  }

  @Test func aReportedSuccessStillNeedsTheSystemToConfirmIt() async {
    var requests = 0
    let players = DefaultPlayers(lookup: { _ in nil }, change: { _, _ in requests += 1 })
    await players.refresh()
    players.selectMedia()
    await players.apply()
    #expect(requests == 1 && players.failure != nil && !players.pending.isEmpty)
  }

  @Test func stoppingDuringConsentFinishesOnlyThePendingRequest() async throws {
    let name = UUID().uuidString
    let store = try #require(UserDefaults(suiteName: name))
    defer { store.removePersistentDomain(forName: name) }
    let defaults = Mutex<[String: URL]>([:])
    var confirm: CheckedContinuation<Void, Never>?
    let players = DefaultPlayers(
      store: store, lookup: { type in defaults.withLock { $0[type.identifier] } },
      change: { url, type in
        await withCheckedContinuation { confirm = $0 }
        defaults.withLock { $0[type.identifier] = url }
      })
    await players.refresh()
    players.selectMedia()
    let count = players.pending.count
    let job = Task { await players.apply() }
    try await until("first change") { confirm != nil }
    players.stop()
    await players.apply()
    confirm?.resume()
    await job.value
    #expect(players.pending.count == count - 1)
    #expect(players.failure == nil && players.applying == nil)
    #expect(defaults.withLock { $0.count } == 1)
  }
}
