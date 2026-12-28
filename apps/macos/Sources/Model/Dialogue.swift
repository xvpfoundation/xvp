import Foundation
import Observation
import XVP

/// Embedded tracks can deliver text only as it plays. Keep the current track's lines in memory.
@Observable final class Dialogue {
  private(set) var lines: [XVPCue] = []
  private var track: MediaTrack.ID?
  @ObservationIgnored private var seen = Set<Line>()
  private struct Line: Hashable {
    let start: Double
    let text: String
  }

  func record(_ cues: [XVPCue], track: MediaTrack.ID?) {
    if self.track != track {
      self.track = track
      lines = []
      seen = []
    }
    guard track != nil else { return }
    for cue in cues
    where lines.count < 10000 && !cue.text.isEmpty && cue.start.isFinite && cue.end > cue.start {
      guard seen.insert(Line(start: cue.start, text: cue.text)).inserted else { continue }
      if let last = lines.last, last.start > cue.start {
        lines.insert(cue, at: lines.firstIndex { $0.start > cue.start } ?? lines.count)
      } else {
        lines.append(cue)
      }
    }
  }

  static func range(_ cue: XVPCue, delay: Double, in limits: ClosedRange<Double>) -> ClosedRange<
    Double
  >? {
    let start = max(limits.lowerBound, cue.start + delay)
    let end = min(limits.upperBound, cue.end + delay)
    guard end - start >= 0.1 else { return nil }
    return start...end
  }
}

extension Session {
  var lines: [XVPCue] {
    player.searchableCues.isEmpty ? dialogue.lines : player.searchableCues
  }

  func playLine(_ cue: XVPCue, repeating: Bool) {
    guard let limits = player.timeline?.seekableRange,
      let range = Dialogue.range(cue, delay: player.subtitleDelay, in: limits)
    else { return }
    loopStart = nil
    player.repeatedSection = repeating ? range : nil
    seek(
      to: repeating ? range.lowerBound : max(limits.lowerBound, range.lowerBound - 0.25),
      quietly: true)
    player.play()
  }

  func downloadCaptions(_ url: URL) async {
    guard let id = queue.currentItem?.id else { return }
    do {
      let data = try await CaptionDownload.fetch(url)
      guard queue.currentItem?.id == id, !Task.isCancelled else { return }
      let track = try await player.addSubtitles(
        data, label: url.deletingPathExtension().lastPathComponent)
      guard queue.currentItem?.id == id, !Task.isCancelled else { return }
      choose(subtitles: track, quietly: true)
      panel = .subtitles
    } catch {
      guard queue.currentItem?.id == id, !Task.isCancelled else { return }
      problem = Problem(
        title: String(localized: .macCaptionError),
        reason: (error as? PlaybackError)?.macDescription ?? String(localized: .macCaptionLinkHelp))
    }
  }
}

nonisolated enum CaptionDownload {
  static func url(_ text: String) -> URL? {
    guard let url = URL(string: text.trimmingCharacters(in: .whitespacesAndNewlines)),
      url.scheme?.lowercased() == "https", url.host?.isEmpty == false,
      url.user == nil, url.password == nil, url.fragment == nil
    else { return nil }
    return url
  }

  /// The player reads no more than this either.
  static func limit(for url: URL) -> Int {
    url.pathExtension.lowercased() == "sup" ? 32 << 20 : 2 << 20
  }

  private final class Redirects: NSObject, URLSessionTaskDelegate {
    func urlSession(
      _ session: URLSession, task: URLSessionTask,
      willPerformHTTPRedirection response: HTTPURLResponse,
      newRequest request: URLRequest
    ) async -> URLRequest? {
      guard let url = request.url, CaptionDownload.url(url.absoluteString) != nil else {
        return nil
      }
      return request
    }
  }

  @concurrent static func fetch(_ url: URL) async throws -> Data {
    guard self.url(url.absoluteString) != nil else { throw URLError(.badURL) }
    let config = URLSessionConfiguration.ephemeral
    config.urlCache = nil
    config.httpCookieStorage = nil
    config.urlCredentialStorage = nil
    config.timeoutIntervalForRequest = 20
    config.timeoutIntervalForResource = 300
    let session = URLSession(configuration: config)
    defer { session.invalidateAndCancel() }
    let (bytes, response) = try await session.bytes(from: url, delegate: Redirects())
    let limit = limit(for: url)
    guard let http = response as? HTTPURLResponse, (200...299).contains(http.statusCode),
      http.expectedContentLength <= limit
    else { throw URLError(.badServerResponse) }
    var data = Data()
    for try await byte in bytes {
      guard data.count < limit else { throw URLError(.dataLengthExceedsMaximum) }
      data.append(byte)
    }
    guard !data.isEmpty else { throw URLError(.zeroByteResource) }
    return data
  }
}
