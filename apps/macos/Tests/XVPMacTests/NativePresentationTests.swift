import AVFoundation
import AppKit
import Testing
import VideoToolbox

@testable import MacUI

@Suite(.serialized) struct NativePresentationTests {
  @Test func zoomDoesNotRoundAwayTheLastPointOfThePanelOrControls() {
    for (screenWidth, screenHeight, filmWidth) in [
      (360, 640, 1144), (516, 810, 1640), (616, 320, 2312), (616, 340, 2312),
      (900, 1440, 5064), (940, 1880, 5288),
    ] {
      let size = WindowGeometry.largestWindow(
        for: CGSize(width: filmWidth, height: 1080), hasPanel: true,
        in: CGSize(width: screenWidth, height: screenHeight))
      #expect(
        size.width >= WindowGeometry.least.width && size.height >= WindowGeometry.least.height)
      #expect(
        size.width >= WindowGeometry.widthWithPanel || size.height >= WindowGeometry.heightWithPanel
      )
    }
  }

  @Test func unusualMoviesKeepTheWindowAndItsControlsOnScreen() {
    for screen in [
      CGRect(x: -720, y: -120, width: 720, height: 1280),
      CGRect(x: 1920, y: 80, width: 2560, height: 540),
      CGRect(x: 0, y: 86, width: 1920, height: 964),
      CGRect(x: 0, y: 0, width: 512, height: 820),
    ] {
      for (width, height) in [(720, 1280), (4096, 800), (320, 1920), (8192, 256), (1, 1)] {
        let film = CGSize(width: width, height: height)
        let ratio = WindowGeometry.windowShape(for: film, hasPanel: true, in: screen.size)
        let panel = WindowGeometry.minimum(for: ratio, hasPanel: true)
        #expect(panel.width <= screen.width && panel.height <= screen.height)
        #expect(
          panel.width >= WindowGeometry.widthWithPanel
            || panel.height >= WindowGeometry.heightWithPanel)
        let opening = WindowGeometry.opening(film, screen: screen)
        for frame in [
          opening, WindowGeometry.reshape(screen, to: film, screen: screen),
          WindowGeometry.resize(opening, width: 10, picture: film, screen: screen),
          WindowGeometry.resize(opening, width: 16000, picture: film, screen: screen),
        ] {
          #expect(screen.contains(frame))
          #expect(frame.width >= WindowGeometry.least.width)
          #expect(frame.height >= WindowGeometry.least.height)
        }
      }
    }
  }

  @Test func nativePictureInPicture() async throws {
    _ = NSApplication.shared
    let video = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    try await checkPictureInPicture(video, aspect: 16.0 / 9, widths: [328, 900, 450])
  }

  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_PIP_PORTRAIT"] != nil))
  func portraitPictureInPicture() async throws {
    _ = NSApplication.shared
    let video = URL(filePath: try #require(ProcessInfo.processInfo.environment["XVP_PIP_PORTRAIT"]))
    try await checkPictureInPicture(video, aspect: 9.0 / 16, widths: [180, 360, 234])
  }

  private func checkPictureInPicture(_ video: URL, aspect: Double, widths: [Double]) async throws {
    let session = Session(isPrivate: true)
    let host = PlayerWindowController(session: session)
    defer { host.discard() }
    session.open([video])
    host.bringToFront()
    let pip = session.player.pictureInPicture
    for _ in 0..<120 where !pip.isPossible {
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(pip.isPossible)
    session.player.pause()
    try await Task.sleep(for: .milliseconds(260))
    let source = try #require(videoLayer(in: host.window.contentView?.layer))
    let main = host.window.frame
    let position = session.player.clock.time
    func resizePanel() async throws {
      let panel = try #require(
        NSApp.windows.first { $0.className.contains("PIPPanel") && $0.isVisible })
      for width in widths {
        let target = CGSize(width: width, height: width / aspect)
        panel.setContentSize(target)
        panel.layoutIfNeeded()
        try await Task.sleep(for: .milliseconds(300))
        let actual = try #require(panel.contentView?.bounds.size)
        #expect(abs(actual.width - target.width) <= 1)
        #expect(abs(actual.height - target.height) <= 1)
        if #available(macOS 27, *),
          let host = panel.contentView?.subviews.first?.subviews.first,
          let backdrop = host.subviews.first?.layer, backdrop.contents == nil,
          backdrop.frame.intersects(CGRect(origin: .zero, size: actual))
        {
          #expect((backdrop.backgroundColor?.alpha ?? 0) == 0)
        }
        #expect(abs(source.bounds.width - actual.width) <= 1)
        #expect(abs(source.bounds.height - actual.height) <= 1)
        #expect(source.videoGravity == .resizeAspect)
        #expect(host.window.frame.size == main.size)
      }
    }
    var hasVisiblePanel: Bool {
      NSApp.windows.contains { $0.className.contains("PIPPanel") && $0.isVisible }
    }
    let rounds = ProcessInfo.processInfo.environment["XVP_PIP_STRESS"] == "1" ? 20 : 1
    for _ in 0..<rounds {
      try await openPanel(session, using: pip.toggle)
      try await resizePanel()
      #expect(!session.isPlaying)
      try await checkReturn(of: session, source: source)
      try await Task.sleep(for: .seconds(1))
      #expect(!pip.isActive)
      #expect(videoLayer(in: host.window.contentView?.layer) === source)
      #expect(!hasVisiblePanel)
      #expect(session.url == video)
      #expect(abs(session.player.clock.time - position) < 0.1)
      #expect(!session.isPlaying)
    }
  }

  @Test func theNativePanelShowsTheSelectedSubtitles() async throws {
    _ = NSApplication.shared
    let video = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let session = Session(isPrivate: true)
    session.player.isMuted = true
    let host = PlayerWindowController(session: session)
    defer { host.discard() }
    session.open([video])
    host.bringToFront()
    let player = session.player
    let pip = player.pictureInPicture
    for _ in 0..<120 where !pip.isPossible {
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(pip.isPossible)
    player.pause()
    host.window.setContentSize(CGSize(width: 960, height: 540))
    host.window.center()
    try await Task.sleep(for: .milliseconds(350))
    let source = try #require(videoLayer(in: host.window.contentView?.layer))
    // The layer can use compressed pixels. Transfer both pictures to the same kind of
    // surface. A transfer to ordinary memory can round the colors differently.
    struct Picture: Equatable {
      var top = Data()
      var bottom = Data()
    }
    var transfer: VTPixelTransferSession?
    try #require(
      VTPixelTransferSessionCreate(allocator: nil, pixelTransferSessionOut: &transfer) == 0)
    let copier = try #require(transfer)
    let (width, height) = (320, 180)
    var plain: CVPixelBuffer?
    try #require(
      CVPixelBufferCreate(
        nil, width, height, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        [kCVPixelBufferIOSurfacePropertiesKey: [:]] as CFDictionary, &plain) == kCVReturnSuccess)
    let buffer = try #require(plain)
    func pixels() throws -> Picture? {
      guard let frame = source.sampleBufferRenderer.displayedPixelBuffer() else { return nil }
      try #require(CVPixelBufferGetWidth(frame) == width)
      try #require(CVPixelBufferGetHeight(frame) == height)
      try #require(VTPixelTransferSessionTransferImage(copier, from: frame, to: buffer) == 0)
      try #require(CVPixelBufferLockBaseAddress(buffer, .readOnly) == kCVReturnSuccess)
      defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
      var picture = Picture()
      for plane in 0..<2 {
        let base = try #require(CVPixelBufferGetBaseAddressOfPlane(buffer, plane))
        let count = CVPixelBufferGetHeightOfPlane(buffer, plane)
        let pitch = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane)
        try #require(pitch >= width)
        for y in 0..<count {
          let row = base.advanced(by: y * pitch).assumingMemoryBound(to: UInt8.self)
          if y < count / 2 {
            picture.top.append(row, count: width)
          } else {
            picture.bottom.append(row, count: width)
          }
        }
      }
      return picture
    }
    func waitForPicture(_ name: String, _ matches: (Picture) -> Bool) async throws -> Picture {
      let end = ContinuousClock.now + .seconds(3)
      // A seek or a caption change can present a different picture on its way to the still.
      var previous: Picture?
      while ContinuousClock.now < end {
        let current = try pixels()
        if let current, current == previous, matches(current) { return current }
        previous = current
        try await Task.sleep(for: .milliseconds(50))
      }
      let frame = try #require(try pixels())
      #expect(frame == previous && matches(frame), "\(name) at \(player.currentTime)")
      return frame
    }
    // A completed seek can still leave the previous picture on the display layer.
    let first = try await waitForPicture("first picture") { _ in true }
    try await player.seek(to: 1)
    let data = Data("WEBVTT\n\n00:00.500 --> 00:01.500\nالعربية English\n".utf8)
    let track = try await player.addSubtitles(data, label: "Text")
    player.selectedSubtitleTrack = track
    let before = try await waitForPicture("original") { $0 != first }
    try await openPanel(session, using: pip.start)
    // A different frame also changes the bottom half. Only the subtitles may change.
    let shown = try await waitForPicture("subtitles in the small window") {
      $0.top == before.top && $0.bottom != before.bottom
    }
    let second = Data("WEBVTT\n\n00:00.500 --> 00:01.500\nSecond line\n".utf8)
    player.secondarySubtitleTrack = try await player.addSubtitles(second, label: "Second")
    let both = try await waitForPicture("both languages") {
      $0.top != before.top && $0.bottom == shown.bottom
    }
    player.subtitleDelay = 2
    _ = try await waitForPicture("the second language alone") {
      $0.top == both.top && $0.bottom == before.bottom
    }
    player.secondarySubtitleTrack = nil
    let delayed = try await waitForPicture("delayed subtitles") { $0 == before }
    #expect(shown.top == delayed.top)
    player.subtitleDelay = 0
    _ = try await waitForPicture("subtitles after reset") { $0 == shown }
    player.selectedSubtitleTrack = try await player.addSubtitles(discSubtitles(), label: "Pictures")
    let pictures = try await waitForPicture("Blu-ray subtitles in the small window") {
      $0 != shown && $0 != before
    }
    player.subtitleDelay = 2
    _ = try await waitForPicture("before the Blu-ray subtitles") { $0 == before }
    player.subtitleDelay = 0
    _ = try await waitForPicture("the same Blu-ray picture after reset") { $0 == pictures }
    player.selectedSubtitleTrack = track
    _ = try await waitForPicture("back to text") { $0 == shown }
    try await checkReturn(of: session, source: source)
    try await Task.sleep(for: .seconds(1))
    _ = try await waitForPicture("original picture on return") { $0 == before }
    #expect(!pip.isActive)
    #expect(!session.isPlaying)
  }

  @Test func playbackContinuesAcrossNativeReturn() async throws {
    _ = NSApplication.shared
    let video = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../../../testdata/Clip.mp4").standardizedFileURL
    let session = Session(isPrivate: true)
    session.player.isMuted = true
    let host = PlayerWindowController(session: session)
    defer { host.discard() }
    session.open([video])
    host.bringToFront()
    let pip = session.player.pictureInPicture
    for _ in 0..<120 where !pip.isPossible {
      try await Task.sleep(for: .milliseconds(50))
    }
    try #require(pip.isPossible)
    session.player.pause()
    host.window.setContentSize(CGSize(width: 960, height: 540))
    host.window.center()
    try await Task.sleep(for: .milliseconds(350))
    let position = session.player.clock.time
    try await openPanel(session, using: pip.start)
    session.player.play()
    try await Task.sleep(for: .milliseconds(550))
    let advanced = session.player.clock.time
    #expect(advanced > position)
    #expect(session.isPlaying)
    let source = try #require(videoLayer(in: host.window.contentView?.layer))
    try await checkReturn(of: session, source: source)
    try await Task.sleep(for: .seconds(1))
    #expect(!pip.isActive)
    #expect(session.url == video)
    #expect(session.isPlaying)
    #expect(session.player.clock.time > advanced)
  }

  // Pausing or seeking can flush the layer after it first becomes ready. Starting the panel
  // then does nothing. Wait for readiness within the same second we allow for opening.
  private func openPanel(_ session: Session, using open: () -> Void) async throws {
    let pip = session.player.pictureInPicture
    let deadline = ContinuousClock.now + .seconds(1)
    while !pip.isPossible {
      try #require(ContinuousClock.now < deadline)
      try await Task.sleep(for: .milliseconds(50))
    }
    open()
    try await Task.sleep(until: deadline, clock: .continuous)
    try #require(pip.isActive)
  }

  /// The system removes the backdrop completely by the time didStop arrives.
  private func checkReturn(of session: Session, source: AVSampleBufferDisplayLayer) async throws {
    // A strong reference would keep the panel alive after the system closes it.
    var panel: NSWindow? {
      NSApp.windows.first { $0.className.contains("PIPPanel") && $0.isVisible }
    }
    try #require(panel != nil)
    session.player.pictureInPicture.stop()
    guard #available(macOS 27, *) else { return }
    for _ in 0..<24 {
      guard let content = panel?.contentView else { return }
      #expect(abs(content.bounds.width - source.bounds.width) <= 1)
      #expect(abs(content.bounds.height - source.bounds.height) <= 1)
      guard let host = content.subviews.first?.subviews.first,
        let backdrop = host.subviews.first?.layer, backdrop.contents == nil
      else { return }
      let overlap = backdrop.frame.intersection(content.bounds)
      if !overlap.isEmpty, (backdrop.backgroundColor?.alpha ?? 0) > 0 {
        Issue.record("Opaque PiP backdrop covers \(overlap) on return")
        return
      }
      try await Task.sleep(for: .milliseconds(16))
    }
  }

  @Test func smallWindowPreservesVideoShape() {
    for size in [
      CGSize(width: 720, height: 1280), CGSize(width: 4096, height: 1728),
      CGSize(width: 1920, height: 1080), CGSize(width: 1080, height: 1080),
    ] {
      for width in [270.0, 340, 640, 880, 1200] {
        let area = CGSize(width: width, height: 700)
        let place = PictureSettings().place(of: size, in: area)
        let fit = CGSize(width: place.width * width, height: place.height * area.height)
        #expect(place.midX == 0.5)
        #expect(place.midY == 0.5)
        let window = WindowGeometry.fit(size, in: area)
        #expect(window.width == (fit.width + 0.000001).rounded(.down))
        #expect(window.height == (fit.height + 0.000001).rounded(.down))
        #expect(fit.width <= width + 0.001)
        #expect(fit.height <= 700.001)
        #expect(abs(fit.width / fit.height - size.width / size.height) < 0.0001)
      }
    }
  }

  @Test func appIconHasVectorArtwork() throws {
    let source = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
      .appending(path: "../../XVP.icon").standardizedFileURL
    let data = try Data(contentsOf: source.appending(path: "icon.json"))
    let info = try #require(JSONSerialization.jsonObject(with: data) as? [String: Any])
    let groups = try #require(info["groups"] as? [[String: Any]])
    let layers = groups.flatMap { $0["layers"] as? [[String: Any]] ?? [] }
    try #require(layers.count == 1)
    let mark = source.appending(path: "../../../brand/svg/mark.svg").standardizedFileURL
    let symbol = try String(contentsOf: mark, encoding: .utf8)
    let path = try #require(symbol.split(separator: "\n").first { $0.hasPrefix("<path ") })
    for layer in layers {
      let name = try #require(layer["image-name"] as? String)
      let artwork = source.appending(path: "Assets").appending(path: name)
      #expect(artwork.pathExtension == "svg")
      #expect(FileManager.default.fileExists(atPath: artwork.path))
      let vector = try String(contentsOf: artwork, encoding: .utf8)
      #expect(vector.contains(path))
    }
  }
}

func videoLayer(in root: CALayer?) -> AVSampleBufferDisplayLayer? {
  if let video = root as? AVSampleBufferDisplayLayer { return video }
  for layer in root?.sublayers ?? [] {
    if let video = videoLayer(in: layer) { return video }
  }
  return nil
}
