import CoreGraphics
import Foundation
import XVP

/// Quick Look owns its player. It has no connection to the app's windows or history.
@MainActor package final class FinderMovie {
  package let player = Player()

  private var request = UUID()

  package init() {}

  package func open(_ url: URL) async throws {
    try Task.checkCancellation()
    close()
    let current = request
    try Self.check(url)
    do {
      var options = PlaybackOptions()
      options.route = .engine
      try await player.open(url, options: options)
      // Rotated video can report its display size after open returns.
      let deadline = ContinuousClock.now + .seconds(3)
      while request == current, player.pictureSize == nil, !player.videoTracks.isEmpty,
        ContinuousClock.now < deadline
      {
        try await Task.sleep(for: .milliseconds(10))
      }
      try Task.checkCancellation()
      guard request == current else { throw CancellationError() }
      guard let size = player.pictureSize, size.width > 0, size.height > 0 else {
        throw CocoaError(.fileReadCorruptFile)
      }
    } catch {
      guard request == current else { throw CancellationError() }
      close()
      try Task.checkCancellation()
      throw error
    }
  }

  package func close() {
    request = UUID()
    player.close()
  }

  private nonisolated static func check(_ url: URL) throws {
    guard url.isFileURL, (url.host ?? "").isEmpty, url.pathExtension.lowercased() == "mkv"
    else { throw CocoaError(.fileReadUnsupportedScheme) }
  }

  package nonisolated static func thumbnail(_ url: URL, pixels: Int) async throws -> CGImage {
    try check(url)
    try Task.checkCancellation()
    return try await XVPMedia.thumbnail(url, at: 0, maximumSize: min(pixels, 4096))
  }

  package nonisolated static func fit(_ image: CGImage, in size: CGSize) -> CGSize {
    let width = CGFloat(image.width)
    let height = CGFloat(image.height)
    let scale = min(size.width / width, size.height / height)
    return CGSize(width: width * scale, height: height * scale)
  }
}
