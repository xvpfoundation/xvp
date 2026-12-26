import AVFoundation
import Testing

@Suite struct StreamMakerTests {
  /// The streams of the tests are only worth something if Apple's player likes them.
  @Test func theSystemPlaysAMadeStream() async throws {
    let files = try await StreamMaker(duration: 4).files()
    for path in ["index.m3u8", "sound/index.m3u8", "v0/index.m3u8", "v0/init.mp4", "v0/1.m4s"] {
      #expect(files[path] != nil, "\(path)")
    }
    let server = try await MediaServer(files)
    let asset = AVURLAsset(url: server.url.appending(path: "index.m3u8"))
    #expect(try await asset.load(.isPlayable))
    #expect(abs(try await asset.load(.duration).seconds - 4) < 0.1)
  }

  /// A decoder needs some pictures before others that are shown earlier. The tests of the
  /// outputs count on that.
  @Test func someOfThePicturesReferToALaterOne() async throws {
    let files = try await StreamMaker(duration: 4, frameRate: 4, hasSound: false).files()
    let file = URL.temporaryDirectory.appending(path: "\(UUID()).mp4")
    defer { try? FileManager.default.removeItem(at: file) }
    let parts = ["init.mp4", "0.m4s"].map { files["v0/\($0)"] ?? Data() }
    try (parts[0] + parts[1]).write(to: file)
    let asset = AVURLAsset(url: file)
    let track = try #require(try await asset.loadTracks(withMediaType: .video).first)
    let reader = try AVAssetReader(asset: asset)
    let output = AVAssetReaderTrackOutput(track: track, outputSettings: nil)
    reader.add(output)
    reader.startReading()
    var times: [Double] = []
    while let sample = output.copyNextSampleBuffer() {
      if sample.numSamples > 0 { times.append(sample.presentationTimeStamp.seconds) }
    }
    #expect(times.count == 8)
    #expect(times != times.sorted(), "\(times)")
  }
}
