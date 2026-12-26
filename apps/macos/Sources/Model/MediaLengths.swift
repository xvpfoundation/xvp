import Foundation
import XVP

/// Finds out how long the files of a playlist are, a few at a time, and remembers it.
final class MediaLengths {
  static let shared = MediaLengths()

  private var known: [URL: String] = [:]
  private var running = 0
  private var waiting: [CheckedContinuation<Void, Never>] = []

  func text(of url: URL) async -> String? {
    if let text = known[url] { return text }
    await enter()
    defer { leave() }
    guard !Task.isCancelled else { return nil }
    let media = try? await XVPMedia.inspect(url)
    guard let duration = media?.duration, duration > 0 else { return nil }
    let text = Timecode.text(duration)
    known[url] = text
    return text
  }

  private func enter() async {
    if running < 2 {
      running += 1
    } else {
      await withCheckedContinuation { waiting.append($0) }
    }
  }

  private func leave() {
    if waiting.isEmpty { running -= 1 } else { waiting.removeFirst().resume() }
  }
}
