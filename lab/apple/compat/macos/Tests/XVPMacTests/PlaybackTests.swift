import Foundation
import Testing

@testable import XVPMac

struct PlaybackTests {
  @Test(arguments: [
    "file:///tmp/clip.mp4", "https://user:secret@example.com/movie", "ftp://example.com/movie",
    "http:///movie", "https://example.com:65536/video", "movie.mp4",
  ])
  func invalidAddress(_ value: String) {
    #expect(MediaSource.stream(value) == nil)
  }

  @Test func acceptsSignedAddressWithoutExposingQueryInTitle() throws {
    let url = try #require(MediaSource.stream("  https://example.com/movie?signature=a%2Bb\n"))
    let source = MediaSource(url: url, autoplay: true, scoped: false)
    #expect(source.title == "example.com")
    #expect(source.url.absoluteString == "https://example.com/movie?signature=a%2Bb")
  }

  @Test @MainActor func invalidReplacementPreservesSelection() async throws {
    // Selecting a source does not open the network. The window owns the load task.
    let playback = DesktopPlayback()
    defer { playback.close() }
    let first = try #require(MediaSource.stream("https://example.com/video"))
    playback.select(first)
    await playback.selection?.value
    let id = try #require(playback.source?.id)
    playback.select(try #require(URL(string: "https://name:secret@example.com/video")))
    #expect(playback.source?.id == id)
    #expect(playback.actionError != nil)
    playback.actionError = nil
    let missing = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
    playback.select(missing)
    await playback.selection?.value
    #expect(playback.source?.id == id)
    #expect(playback.actionError != nil)
  }

  @Test @MainActor func closeRetiresPendingSelection() async throws {
    let playback = DesktopPlayback()
    let url = try #require(MediaSource.stream("http://127.0.0.1:5185/stream"))
    playback.select(url)
    let pending = try #require(playback.selection)
    playback.close()
    await pending.value
    #expect(playback.source == nil)
    #expect(playback.actionError == nil)
  }

  @Test @MainActor func rejectedAddressKeepsPendingSelection() async throws {
    let playback = DesktopPlayback()
    defer { playback.close() }
    let valid = try #require(MediaSource.stream("https://example.com/video"))
    let invalid = try #require(URL(string: "https://user:secret@example.com/video"))
    playback.select(valid, autoplay: false)
    playback.select(invalid)
    await playback.selection?.value
    #expect(playback.source?.url == valid)
    #expect(playback.source?.autoplay == false)
    #expect(playback.actionError != nil)
  }

  @Test(.timeLimit(.minutes(1))) @MainActor
  func pausedSeekAndReplacementRetireOldCommands() async throws {
    let fixtures = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../xvp-apple/Tests/XVPTests/Fixtures").standardizedFileURL
    let playback = DesktopPlayback()
    let player = playback.player
    player.isMuted = true
    defer { playback.close() }

    func load(_ file: String) async throws -> MediaSource {
      let url = fixtures.appending(path: file)
      playback.select(url, autoplay: false)
      await playback.selection?.value
      let item = try #require(playback.source)
      try #require(item.url == url)
      await playback.load(item)
      try #require(playback.problem == nil)
      try #require(player.state == .paused)
      #expect(player.isMuted && !player.wantsPlayback)
      return item
    }

    func wait(until ready: () -> Bool) async throws {
      let deadline = ContinuousClock.now + .seconds(5)
      while !ready() {
        try #require(ContinuousClock.now < deadline)
        try await Task.sleep(for: .milliseconds(10))
      }
    }

    let first = try await load("Tracks.mkv")
    try #require(playback.canSeek)
    playback.skip(1.5)
    try await wait {
      player.requestedPosition == nil && abs(player.currentTime - 1.5) < 0.1
        && player.progress.videoFrames > 0
    }
    #expect(player.state == .paused && player.playbackRate == 0)
    #expect(playback.actionError == nil)

    // Hold a command across replacement, then fail it while the new output is active.
    var pending: CheckedContinuation<Void, Never>?
    var finished = false
    defer { pending?.resume() }
    playback.perform {
      await withCheckedContinuation { pending = $0 }
      finished = true
      throw CocoaError(.fileReadCorruptFile)
    }
    try await wait { pending != nil }
    let replacement = try await load("Clip.mp4")
    pending?.resume()
    pending = nil
    try await wait { finished }
    await playback.load(first)
    #expect(playback.source?.id == replacement.id)
    #expect(!player.usesSoftwareDecoding)
    #expect(player.currentTime < 0.1)
    #expect(playback.actionError == nil)

    playback.close()
    await playback.load(replacement)
    #expect(playback.source == nil)
    #expect(player.state == .idle)
    #expect(!playback.canSeek)
    try await player.shutdown(timeout: .seconds(3))
  }
}
