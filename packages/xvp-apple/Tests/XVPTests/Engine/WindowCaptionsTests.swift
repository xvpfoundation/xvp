import AVFoundation
import Testing

@testable import XVP

@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct WindowCaptionsTests {
  private func lines(_ words: String) async throws -> CaptionTimeline {
    let source = "WEBVTT\n\n00:00.500 --> 00:01.500\n\(words)\n"
    return CaptionTimeline(try await XVPCue.parse(Data(source.utf8)))
  }

  @Test func eachLanguageFollowsItsOwnDelay() async throws {
    let captions = WindowCaptions(
      WindowText(
        primary: try await lines("English"), delay: 0.25,
        secondary: try await lines("العربية"), secondaryDelay: -0.25))
    #expect(captions.draw(at: 0, embedded: "Off").pixels == nil)
    let arabic = captions.draw(at: 0.25, embedded: "")
    let pixels = try #require(arabic.pixels)
    let bytes = UnsafeBufferPointer(start: pixels, count: Int(arabic.width * arabic.height))
    #expect(bytes.contains(255))
    #expect(bytes.contains(0))
    #expect(captions.draw(at: 0.5, embedded: "").pixels == pixels)
    let both = captions.draw(at: 0.75, embedded: "")
    #expect(both.height > arabic.height)
    let english = captions.draw(at: 1.25, embedded: "")
    #expect(english.height < both.height)
    #expect(captions.draw(at: 1.75, embedded: "").pixels == nil)
  }

  @Test func embeddedTextComesFromThePicture() {
    let captions = WindowCaptions(WindowText())
    #expect(captions.draw(at: 1, embedded: "Hello").pixels != nil)
    #expect(captions.draw(at: 2, embedded: "").pixels == nil)
  }

  @Test(arguments: [PlaybackRoute.engine, .reader])
  func onlyTheSmallWindowHasLettersInThePicture(route: PlaybackRoute) async throws {
    let player = Player.undisturbed()
    defer { player.close() }
    let file = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    var options = PlaybackOptions()
    options.route = route
    try await player.open(file, options: options)
    #expect(player.activeRoute == route)
    let layer = try #require(player.surface?.layer as? AVSampleBufferDisplayLayer)
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    func picture() async throws -> Data {
      try await Task.sleep(for: .milliseconds(200))
      let buffer = try PlayerEngineTests.picture(layer)
      CVPixelBufferLockBaseAddress(buffer, .readOnly)
      defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
      let base = try #require(CVPixelBufferGetBaseAddressOfPlane(buffer, 0))
      let height = CVPixelBufferGetHeightOfPlane(buffer, 0)
      let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, 0)
      let width = CVPixelBufferGetWidthOfPlane(buffer, 0)
      var data = Data()
      for y in 0..<height {
        data.append(base.advanced(by: y * stride).assumingMemoryBound(to: UInt8.self), count: width)
      }
      return data
    }
    let original = try await picture()
    // The layer and VideoToolbox decode the same picture slightly differently.
    // Compare the same decoder with the line just outside and inside its interval.
    let timeline = try await lines("Subtitles")
    player.setWindowText(WindowText(primary: timeline, delay: 1))
    let bare = try await picture()
    player.setWindowText(WindowText(primary: timeline))
    let captioned = try await picture()
    #expect(original.count == captioned.count)
    let top = bare.prefix(bare.count / 2) == captioned.prefix(original.count / 2)
    #expect(top)
    let bottom = bare.suffix(bare.count / 2) != captioned.suffix(original.count / 2)
    #expect(bottom)
    player.setWindowText(nil)
    let back = try await picture()
    #expect(original == back)
  }
}
