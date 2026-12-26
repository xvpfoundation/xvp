import Foundation
import XVP

@main
struct CacheWriter {
  enum Failure: Error { case input, missing, eviction, playback, lock }

  static func main() async {
    do {
      try await run()
    } catch {
      print("XVP CACHE error", error)
      exit(1)
    }
  }

  @MainActor static func run() async throws {
    let args = CommandLine.arguments
    guard args.count == 6, let port = UInt16(args[2]), let bytes = Int(args[3]),
      let count = Int(args[4]), count > 0
    else { throw Failure.input }
    let dir = URL(filePath: args[1])
    let name = dir.lastPathComponent
    let path = URL.cachesDirectory.appending(path: "XVP/Offline/v1").appending(path: name)
    guard name.hasPrefix("xvp-audit-"),
      dir.resolvingSymlinksInPath().path == path.resolvingSymlinksInPath().path
    else { throw Failure.input }
    let cache = try XVPOfflineCache(name: name, maxBytes: bytes * count, maxEntries: count)
    switch args[5] {
    case "busy":
      do {
        _ = try await cache.entries()
        throw Failure.lock
      } catch XVPOfflineCache.Failure.busy {
        print("XVP CACHE busy")
      }
    case "verify":
      let keys = try await cache.entries().map(\.key)
      print("XVP CACHE retained=\(keys.count) expected=\(count)")
      guard Set(keys) == Set((0..<count).map { String($0) }), keys.count == count else {
        throw Failure.missing
      }
      for key in keys {
        guard let source = try await cache.source(for: key), source.length == UInt64(bytes) else {
          throw Failure.missing
        }
      }
      guard let held = try await cache.source(for: "0") else { throw Failure.missing }
      try await cache.removeAll()
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      try await player.open(held, autoplay: true)
      let deadline = ContinuousClock.now + .seconds(5)
      while player.currentTime < 0.25 || player.progress.videoFrames < 3
        || player.progress.audioBuffers < 1
      {
        guard ContinuousClock.now < deadline else { throw Failure.playback }
        try await Task.sleep(for: .milliseconds(20))
      }
      player.pause()
      try await player.seek(to: 2)
      guard abs(player.currentTime - 2) < 0.1, try await cache.entries().isEmpty else {
        throw Failure.playback
      }
      try await player.shutdown(timeout: .seconds(2))
      print("XVP CACHE held snapshot played and sought after eviction")
    default:
      guard let key = Int(args[5]), let file = URL(string: "http://127.0.0.1:\(port)/\(key)") else {
        throw Failure.input
      }
      let victims = try await cache.download(file, for: String(key))
      guard victims.isEmpty else { throw Failure.eviction }
      print("XVP CACHE key=\(key)")
    }
  }
}
