import AVFoundation
import AppKit
import QuickLookThumbnailing
import Testing
import XVP

@testable import FinderMedia

@Suite(.serialized) struct FinderTests {
  @Test func bundledDocumentsIncludeIconsAndKeepFoldersOut() throws {
    let file = URL(filePath: #filePath).deletingLastPathComponent().appending(
      path: "../../Info.plist")
    let info =
      try PropertyListSerialization.propertyList(
        from: Data(contentsOf: file), format: nil) as? [String: Any]
    let documents = try #require(info?["CFBundleDocumentTypes"] as? [[String: Any]])
    var icons: [String: String] = [:]
    for document in documents {
      let icon = document["CFBundleTypeIconFile"] as? String
      #expect(icon != info?["CFBundleIconFile"] as? String)
      let types = document["LSItemContentTypes"] as? [String] ?? []
      for id in types {
        if id == "public.folder" { #expect(icon == nil) }
        icons[id] = icon
      }
    }
    #expect(icons["public.mpeg-4"] == "Media-MP4.icns")
    #expect(icons["com.apple.quicktime-movie"] == "Media-MOV.icns")
    #expect(icons["public.mp3"] == "Media-MP3.icns")
    let imported = try #require(info?["UTImportedTypeDeclarations"] as? [[String: Any]])
    let mkv = try #require(
      imported.first { $0["UTTypeIdentifier"] as? String == "org.matroska.mkv" })
    let badge = try #require(mkv["UTTypeIcons"] as? [String: String])
    #expect(badge["UTTypeIconText"] == "MKV")
    #expect(icons["org.matroska.mkv"] == nil)
  }

  /// Use the system service so missing registration cannot pass as a working thumbnail.
  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_FINDER"] == "1"))
  func quickLookDeliversNewMatroskaThumbnails() async throws {
    let source = clip
    let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false)
    defer { try? FileManager.default.removeItem(at: folder) }
    try await withThrowingTaskGroup(of: Void.self) { batch in
      for index in 0..<24 {
        batch.addTask {
          let file = folder.appending(path: "\(index).mkv")
          try FileManager.default.copyItem(at: source, to: file)
          let points = [32, 64, 128, 256][index % 4]
          let scale = index / 4 % 2 + 1
          let request = QLThumbnailGenerator.Request(
            fileAt: file, size: CGSize(width: points, height: points), scale: CGFloat(scale),
            representationTypes: .thumbnail)
          let picture = try await QLThumbnailGenerator.shared.generateBestRepresentation(
            for: request)
          #expect(picture.type == .thumbnail)
          #expect(picture.cgImage.width == points * scale)
          #expect(picture.cgImage.height == points * scale * 9 / 16)
        }
      }
      try await batch.waitForAll()
    }
  }

  @Test func movingOnCancelsOutstandingWork() async throws {
    _ = NSApplication.shared
    let preview = FinderMovie()
    defer { preview.close() }
    let file = clip
    for _ in 0..<20 {
      let open = Task { try await preview.open(file) }
      let still = Task { try await FinderMovie.thumbnail(file, pixels: 120) }
      open.cancel()
      still.cancel()
      await #expect(throws: CancellationError.self) { try await open.value }
      await #expect(throws: CancellationError.self) { try await still.value }
      #expect(preview.player.pictureSize == nil)
    }
    try await preview.open(file)
    #expect(preview.player.pictureSize != nil)
  }

  private var clip: URL {
    URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Tracks.mkv").standardizedFileURL
  }

  @Test func thumbnailFitsTheFinderRequest() async throws {
    for size in [32, 96, 512] {
      let image = try await FinderMovie.thumbnail(clip, pixels: size)
      #expect(max(image.width, image.height) <= size)
      let frame = FinderMovie.fit(image, in: CGSize(width: 128, height: 72))
      #expect(frame.width <= 128 && frame.height <= 72)
      #expect(abs(frame.width / frame.height - Double(image.width) / Double(image.height)) < 0.001)
    }
  }

  @Test func rotatedVideoOpensInConcurrentPreviews() async throws {
    _ = NSApplication.shared
    let film = URL.temporaryDirectory.appending(path: UUID().uuidString + ".mkv")
    defer { try? FileManager.default.removeItem(at: film) }
    try await writeRotatedVideo(to: film)
    let previews = (0..<4).map { _ in FinderMovie() }
    defer { for preview in previews { preview.close() } }
    let openings = previews.map { preview in Task { try await preview.open(film) } }
    for (preview, opening) in zip(previews, openings) {
      try await opening.value
      #expect(preview.player.pictureSize == CGSize(width: 2160, height: 3840))
    }
  }

  private func writeRotatedVideo(to file: URL) async throws {
    let width = 3840
    let height = 2160
    let writer = try AVAssetWriter(url: file, fileType: .mp4)
    let input = AVAssetWriterInput(
      mediaType: .video,
      outputSettings: [
        AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: width, AVVideoHeightKey: height,
      ])
    input.transform = CGAffineTransform(rotationAngle: .pi / 2)
    let pictures = AVAssetWriterInputPixelBufferAdaptor(
      assetWriterInput: input, sourcePixelBufferAttributes: nil)
    writer.add(input)
    try #require(writer.startWriting())
    writer.startSession(atSourceTime: .zero)
    var buffer: CVPixelBuffer?
    CVPixelBufferCreate(nil, width, height, kCVPixelFormatType_32BGRA, nil, &buffer)
    let picture = try #require(buffer)
    CVPixelBufferLockBaseAddress(picture, [])
    memset(CVPixelBufferGetBaseAddress(picture), 0, CVPixelBufferGetDataSize(picture))
    CVPixelBufferUnlockBaseAddress(picture, [])
    try #require(pictures.append(picture, withPresentationTime: .zero))
    writer.endSession(atSourceTime: CMTime(value: 1, timescale: 1))
    input.markAsFinished()
    await writer.finishWriting()
    try #require(writer.status == .completed)
  }

  @Test func movingThroughFilesStopsThePreviousPreview() async throws {
    _ = NSApplication.shared
    let preview = FinderMovie()
    defer { preview.close() }
    for _ in 0..<12 {
      try await preview.open(clip)
      #expect(preview.player.pictureSize != nil)
      preview.close()
      #expect(!preview.player.isPlaying)
    }
    let invalid = URL.temporaryDirectory.appending(path: UUID().uuidString + ".mkv")
    try Data([0, 1, 2]).write(to: invalid)
    defer { try? FileManager.default.removeItem(at: invalid) }
    await #expect(throws: (any Error).self) { try await preview.open(invalid) }
    await #expect(throws: (any Error).self) {
      try await FinderMovie.thumbnail(invalid, pixels: 120)
    }
    let remote = try #require(URL(string: "https://example.org/a.mkv"))
    await #expect(throws: (any Error).self) { try await preview.open(remote) }
  }
}
