#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import Foundation
  import ImageIO
  import Testing

  @testable import XVP

  private let fixtures = ProcessInfo.processInfo.environment["XVP_ARTWORK"]

  extension CodecTests {
    @Test(.enabled(if: fixtures != nil))
    func embeddedArtwork() async throws {
      let root = URL(fileURLWithPath: try #require(fixtures))
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        SoftwareOutput.observeSubmission = nil
        player.close()
      }
      for name in ["jpeg", "png", "bad"] {
        let input = root.appending(path: name + ".mp3")
        let info = try await XVPMedia.inspect(input)
        let tags = try #require(info.tags)
        #expect(tags["artist"] == "Élodie")
        #expect(tags["title"] == "أغنية <i>signal</i>")
        #expect(tags["album"] == "Sea & Sky")
        #expect(tags["track"] == "3/9")
        #expect(tags["composer"] == String(repeating: "x", count: 512))
        #expect(tags["comment"] == nil && tags["location"] == nil)
        #expect(info.tracks.map(\.kind) == [.audio])
        if name == "bad" {
          #expect(info.artwork == nil)
        } else {
          let cover = try #require(info.artwork)
          let expected = try Data(contentsOf: root.appending(path: "cover." + name))
          #expect(cover.data == expected)
          #expect(cover.mimeType == "image/" + name)
          let source = try #require(CGImageSourceCreateWithData(cover.data as CFData, nil))
          let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
          #expect(image.width == 480 && image.height == 270)
        }
        let probe = MatrixProbe()
        probe.observe(player)
        try await player.open(input, autoplay: true, decoding: .software)
        try await wait(player) { player.currentTime > 0.3 && probe.signalSeconds > 0.2 }
        #expect(player.media?.tags == tags)
        #expect(player.media?.artwork == nil)
        #expect(player.media?.tracks.map(\.kind) == [.audio])
        #expect(probe.firstVideo == nil)
        print(
          "XVP ART \(name) bytes=\(info.artwork?.data.count ?? 0) signal=\(probe.signalSeconds)")
        try await player.shutdown(timeout: .seconds(2))
      }
      let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
      let next = try await XVPMedia.inspect(clip)
      #expect(next.artwork == nil && next.tags?["artist"] != "Élodie")
    }
  }
#endif
