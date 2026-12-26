#if os(macOS)
  import CoreGraphics
  import Foundation
  import Testing

  @testable import XVP

  /// Plays every file and stream of the lab, the way an application would.
  ///
  ///     XVP_LAB=http://127.0.0.1:5185 XVP_LAB_CASES=cases.json swift test --filter PlayerMatrix
  ///
  /// It prints which route played each of them. `XVP_LAB_ONLY` takes some of their names.
  @Suite(.enabled(if: ProcessInfo.processInfo.environment["XVP_LAB"] != nil)) @MainActor
  struct PlayerMatrixTests {
    private static let environment = ProcessInfo.processInfo.environment

    private struct Case: Decodable, Sendable {
      let id, path, expect, container, video, audio: String
      let stamped: Bool
      var live: Bool?
      var isLive: Bool { live == true }
    }

    private struct Problem: Error, CustomStringConvertible {
      let description: String
    }

    @Test(.timeLimit(.minutes(15))) func everythingInTheLabPlays() async throws {
      let base = try #require(Self.environment["XVP_LAB"])
      let file = URL(filePath: try #require(Self.environment["XVP_LAB_CASES"]))
      var cases = try JSONDecoder().decode([Case].self, from: Data(contentsOf: file))
      // A list of channels is for `XVPQueue.playlist`.
      cases.removeAll { $0.container == "M3U" }
      if let only = Self.environment["XVP_LAB_ONLY"]?.split(separator: ",").map(String.init) {
        cases = cases.filter { only.contains($0.id) }
      }
      // Several at a time, because most of a case is waiting. The lab serves four live
      // shows at once.
      await withTaskGroup(of: Void.self) { group in
        var rest = cases[...]
        for _ in 0..<4 {
          if let next = rest.popFirst() { group.addTask { await Self.check(next, at: base) } }
        }
        while await group.next() != nil {
          if let next = rest.popFirst() { group.addTask { await Self.check(next, at: base) } }
        }
      }
    }

    private static func check(_ item: Case, at base: String) async {
      let player = Player.undisturbed()
      defer { player.close() }
      player.isMuted = true
      let start = ContinuousClock.now
      var result = "played"
      do {
        guard let url = URL(string: base + item.path) else { return }
        try await player.open(url, autoplay: true)
        let ready = ContinuousClock.now - start
        try await play(item, player)
        result = "played, ready after \(Int(ready / .milliseconds(1))) ms"
        if item.expect == "reject" { Issue.record("\(item.id) must not play") }
      } catch {
        result = "\(error)"
        if item.expect != "reject" { Issue.record("\(item.id): \(error)") }
      }
      let route = player.activeRoute.map { "\($0)" } ?? "none"
      let reason = player.routeFailure.map { " (engine: \($0.message))" } ?? ""
      print("CASE \(item.id) | \(item.video)+\(item.audio) | \(route) | \(result)\(reason)")
    }

    private static func play(_ item: Case, _ player: Player) async throws {
      let theater = try Theater(player)
      defer { theater.close() }
      let first = player.currentTime
      try await wait(player, "plays") { player.currentTime > first + 1 }
      if item.expect == "recover" {
        // The player notices after a while. Time starts anew with the new connection.
        try await wait(player, "connects again", seconds: 20) {
          if case .reconnecting = player.status { true } else { false }
        }
        try await wait(player, "goes on", seconds: 20) { player.status == .playing }
        let again = player.currentTime
        try await wait(player, "plays again") { player.currentTime > again + 0.5 }
      }
      let hasPicture = item.video != "none" && !item.video.isEmpty
      if hasPicture { try await wait(player, "has a size") { player.pictureSize != nil } }
      guard !item.isLive, player.timeline != nil else { return }
      player.pause()
      for time in [3.6, 1.1] {
        try await player.seek(to: time)
        guard abs(player.currentTime - time) < 0.3 else {
          throw Problem(description: "At \(player.currentTime) instead of \(time)")
        }
        // FFmpeg reads neither times nor key pictures from GXF. After a jump back it shows
        // the next picture only when it plays on.
        guard item.stamped, hasPicture, item.id != "archive" else { continue }
        let expected =
          switch item.id {
          case "one-fps": Int(time) * 4
          case "frozen-picture": 0
          default: Int(time * 4)
          }
        try await expect(picture: expected, player)
      }
    }

    /// Five boxes in a corner of each picture count quarters of a second in binary.
    private static func number(in image: CGImage) -> Int? {
      let context = CGContext(
        data: nil, width: 100, height: 100, bitsPerComponent: 8, bytesPerRow: 100,
        space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
      context?.draw(image, in: CGRect(x: 0, y: 0, width: 100, height: 100))
      guard let pixels = context?.data?.assumingMemoryBound(to: UInt8.self) else { return nil }
      return (0..<5).reduce(0) { $0 | (pixels[400 + 5 * $1 + 2] > 110 ? 1 << $1 : 0) }
    }

    private static func expect(picture expected: Int, _ player: Player) async throws {
      var shown = "nothing"
      for _ in 0..<150 {
        if let image = await player.snapshot() {
          let number = number(in: image)
          if number == expected { return }
          shown = number.map(String.init) ?? "a picture without a number"
        }
        try await Task.sleep(for: .milliseconds(20))
      }
      throw Problem(description: "Shows \(shown) instead of \(expected)")
    }

    private static func wait(
      _ player: Player, _ reason: String, seconds: Double = 12, until isTrue: () -> Bool
    ) async throws {
      let deadline = ContinuousClock.now + .seconds(seconds)
      while !isTrue() {
        if case .failed(let error) = player.status { throw error }
        guard ContinuousClock.now < deadline else {
          throw Problem(description: "\(reason): \(player.status) at \(player.currentTime)")
        }
        try await Task.sleep(for: .milliseconds(10))
      }
    }
  }
#endif
