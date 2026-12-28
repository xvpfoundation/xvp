import AVFoundation
import Testing

@testable import XVP

struct PlaybackToolsTests {
  @Test @MainActor func snapshotAfterTheRendererReleasesItsPicture() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = Player()
    player.isMuted = true
    defer { player.close() }
    try await player.open(clip)
    let route = try #require(player.route as? EngineRoute)
    let renderer = route.stage.layer.sampleBufferRenderer
    await withCheckedContinuation { done in
      renderer.flush(removingDisplayedImage: true) { done.resume() }
    }
    #expect(renderer.displayedPixelBuffer() == nil)
    let picture = try #require(await player.snapshot())
    #expect(picture.width == 320 && picture.height == 180)
    #expect(!player.isPlaying)
  }

  @Test func fallbackErrorsAndMenus() {
    let locale = Locale(identifier: "de-CH")
    #expect(MenuLabels(locale).subtitles == "Subtitles")
    #expect(ErrorLabels.text(.missing, locale).contains("file"))
    #expect(ErrorLabels.text(.refused(status: 410), locale).contains("410"))
  }

  @Test @MainActor func bothTracksCloseWithTheMovie() async throws {
    let player = Player()
    let first = try await player.addSubtitles(
      Data("1\n00:00:00,000 --> 00:00:04,000\nHello\n\n".utf8), label: "First")
    let second = try await player.addSubtitles(
      Data("1\n00:00:00,000 --> 00:00:04,000\nمرحبا\n\n".utf8), label: "Second")
    player.selectedSubtitleTrack = first
    player.secondarySubtitleTrack = second
    #expect(player.cues.first?.text == "Hello")
    #expect(player.secondaryCues.first?.text == "مرحبا")
    player.secondarySubtitleDelay = 1
    #expect(player.secondaryCues.isEmpty)
    player.selectedSubtitleTrack = second
    #expect(player.secondarySubtitleTrack == nil)
    player.close()
    #expect(player.secondaryCues.isEmpty && player.searchableCues.isEmpty)
    #expect(player.secondarySubtitleDelay == 0)
  }
}
