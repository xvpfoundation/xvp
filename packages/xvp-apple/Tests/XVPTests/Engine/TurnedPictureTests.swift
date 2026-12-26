import AVFoundation
import Synchronization
import Testing

@testable import XVP

/// Films that a camera took on its side, and what a file says about its tracks. The system
/// tells how such a film has to look.
@Suite(.serialized) @MainActor struct TurnedPictureTests {
  /// The four numbers of a matrix that turn and flip.
  enum Pose: String, CaseIterable, Sendable {
    case right, over, left, mirror, water, across

    var numbers: [Int32] {
      switch self {
      case .right: [0, 1, -1, 0]
      case .over: [-1, 0, 0, -1]
      case .left: [0, -1, 1, 0]
      case .mirror: [-1, 0, 0, 1]
      case .water: [1, 0, 0, -1]
      case .across: [0, 1, 1, 0]
      }
    }

    var size: CGSize {
      numbers[0] == 0 ? CGSize(width: 180, height: 320) : CGSize(width: 320, height: 180)
    }
  }

  private struct Stalled: Error, CustomStringConvertible { let description: String }

  private func wait(_ reason: String, seconds: Double = 10, until isTrue: () -> Bool) async throws {
    let deadline = ContinuousClock.now + .seconds(seconds)
    while !isTrue() {
      guard ContinuousClock.now < deadline else { throw Stalled(description: reason) }
      try await Task.sleep(for: .milliseconds(10))
    }
  }

  private func options(_ route: PlaybackRoute) -> PlaybackOptions {
    var options = PlaybackOptions()
    options.route = route
    return options
  }

  /// The clip with another matrix, as a file of its own. The numbers of the matrix can be
  /// other than one, the whole movie can have a matrix too, and pixels can be wide.
  private func film(
    _ pose: Pose, by scale: Int32 = 1 << 16, whole: Pose? = nil, isWide: Bool = false
  ) throws -> URL {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    var data = try Data(contentsOf: clip)
    func bytes(_ numbers: [Int32]) -> Data {
      numbers.reduce(into: Data()) { data, number in
        withUnsafeBytes(of: number.bigEndian) { data.append(contentsOf: $0) }
      }
    }
    let one: Int32 = 1 << 16
    let end: Int32 = 1 << 30
    let size = bytes([320 * one, 180 * one])
    let upright = bytes([one, 0, 0, 0, one, 0, 0, 0, end])
    // Only the header of the video has the size behind the matrix.
    let place = try #require(data.firstRange(of: upright + size))
    let turn = pose.numbers.map { $0 * scale }
    // The picture is moved so that nothing of it has a negative place.
    let width: Int32 = isWide ? 640 : 320
    let across = -min(0, pose.numbers[0]) * width - min(0, pose.numbers[2]) * 180
    let down = -min(0, pose.numbers[1]) * width - min(0, pose.numbers[3]) * 180
    let matrix = bytes([turn[0], turn[1], 0, turn[2], turn[3], 0, across * one, down * one, end])
    data.replaceSubrange(place, with: matrix + bytes([width * one, 180 * one]))
    if let whole {
      // The first matrix is the one of the movie.
      let place = try #require(data.firstRange(of: upright))
      let turn = whole.numbers.map { $0 * one }
      data.replaceSubrange(
        place, with: bytes([turn[0], turn[1], 0, turn[2], turn[3], 0]) + bytes([0, 0, end]))
    }
    if isWide {
      // The colors and the bit rate, 39 bytes together, make room for the shape of a pixel.
      let place = try #require(data.firstRange(of: Data("colrnclx".utf8))).lowerBound - 4
      let shape = bytes([16]) + Data("pasp".utf8) + bytes([2, 1])
      let rest = bytes([23]) + Data("free".utf8) + Data(count: 15)
      data.replaceSubrange(place..<place + 39, with: shape + rest)
    }
    let file = URL.temporaryDirectory.appending(path: "\(UUID()).mp4")
    try data.write(to: file)
    return file
  }

  /// What the system shows at a moment.
  private func example(_ file: URL, at time: Double) async throws -> CGImage {
    let generator = AVAssetImageGenerator(asset: AVURLAsset(url: file))
    generator.appliesPreferredTrackTransform = true
    generator.requestedTimeToleranceBefore = .zero
    generator.requestedTimeToleranceAfter = .zero
    return try await generator.image(at: CMTime(seconds: time, preferredTimescale: 600)).image
  }

  /// How far two pictures are apart, from 0 to 255.
  private func distance(_ one: CGImage, _ other: CGImage) throws -> Double {
    func gray(_ image: CGImage) throws -> [UInt8] {
      let context = CGContext(
        data: nil, width: 40, height: 40, bitsPerComponent: 8, bytesPerRow: 40,
        space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
      context?.draw(image, in: CGRect(x: 0, y: 0, width: 40, height: 40))
      let pixels = try #require(context?.data?.assumingMemoryBound(to: UInt8.self))
      return Array(UnsafeBufferPointer(start: pixels, count: 1600))
    }
    let (one, other) = (try gray(one), try gray(other))
    return zip(one, other).reduce(0) { $0 + abs(Double($1.0) - Double($1.1)) } / 1600
  }

  private func isLike(_ image: CGImage, _ example: CGImage) throws -> Bool {
    let isWide = image.width > image.height
    return try isWide == (example.width > example.height) && distance(image, example) < 6
  }

  /// Wait until the player shows the same as the system.
  private func shows(_ example: CGImage, _ player: Player) async throws -> Bool {
    for _ in 0..<150 {
      if let image = await player.snapshot(), try isLike(image, example) { return true }
      try await Task.sleep(for: .milliseconds(20))
    }
    return false
  }

  @Test func thePosesOfTheTestLookDifferent() async throws {
    var examples: [CGImage] = []
    for pose in Pose.allCases {
      let file = try film(pose)
      defer { try? FileManager.default.removeItem(at: file) }
      let image = try await example(file, at: 1)
      #expect(CGSize(width: image.width, height: image.height) == pose.size)
      for other in examples { #expect(try !isLike(image, other), "\(pose)") }
      examples.append(image)
    }
  }

  @Test(arguments: Pose.allCases, [PlaybackRoute.engine, .reader, .system])
  func aFilmFromAPhoneIsUpright(_ pose: Pose, _ route: PlaybackRoute) async throws {
    let file = try film(pose)
    defer { try? FileManager.default.removeItem(at: file) }
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(file, options: options(route))
    #expect(player.activeRoute == route)
    let theater = try Theater(player)
    defer { theater.close() }
    for time in [1.0, 0.25] {
      try await player.seek(to: time)
      let example = try await example(file, at: time)
      #expect(try await shows(example, player), "\(time)")
      #expect(player.pictureSize == pose.size)
      player.previewTime = nil
      player.previewTime = time
      try await wait("shows a preview") { player.previewImage != nil }
      let preview = try #require(player.previewImage)
      let size = CGSize(width: preview.width, height: preview.height)
      #expect(abs(size.width / size.height - pose.size.width / pose.size.height) < 0.05)
      // The preview can be the key picture before that moment.
      let first = try await self.example(file, at: 0)
      #expect(try isLike(preview, example) || isLike(preview, first))
    }
    if route != .system {
      let track = try #require(player.videoTracks.first)
      #expect(route == .reader || track.size == pose.size)
    }
  }

  @Test(arguments: [PlaybackRoute.engine, .reader, .system])
  func onlyTheTurnOfTheTrackCounts(_ route: PlaybackRoute) async throws {
    // Nearly one, twice as much and half as much, and then with a turn of the whole movie.
    let films = [
      try film(.right, by: 65535), try film(.right, by: 2 << 16), try film(.across, by: 1 << 15),
      try film(.right, whole: .right), try film(.mirror, whole: .left),
    ]
    defer { for file in films { try? FileManager.default.removeItem(at: file) } }
    for (index, file) in films.enumerated() {
      let example = try await example(file, at: 1)
      let size = CGSize(width: example.width, height: example.height)
      #expect(size == (index == 4 ? Pose.mirror : .right).size)
      let player = Player.undisturbed()
      defer { player.close() }
      player.isMuted = true
      try await player.open(file, options: options(route))
      let theater = try Theater(player)
      defer { theater.close() }
      try await player.seek(to: 1)
      #expect(try await shows(example, player), "\(index)")
      #expect(player.pictureSize == size, "\(index)")
      #expect(try isLike(try await XVPMedia.thumbnail(file, at: 1), example), "\(index)")
    }
  }

  @Test(arguments: [Pose.right, .over, .left, .mirror, .across])
  func widePixelsAreSquareAfterATurn(_ pose: Pose) async throws {
    let file = try film(pose, isWide: true)
    defer { try? FileManager.default.removeItem(at: file) }
    let example = try await example(file, at: 1)
    let size = CGSize(width: example.width, height: example.height)
    let wide = CGSize(width: 640, height: 180)
    #expect(size == (pose.size.width > 200 ? wide : CGSize(width: 180, height: 640)))
    var shown = size
    #if targetEnvironment(simulator)
      // It cannot turn, flip and scale at once, so this one is right but smaller.
      if pose == .across { shown = CGSize(width: 90, height: 320) }
    #endif
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(file, options: options(.engine))
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    #expect(try await shows(example, player))
    #expect(player.pictureSize == shown)
    let image = try #require(await player.snapshot())
    #expect(CGSize(width: image.width, height: image.height) == shown)
    player.previewTime = 1
    try await wait("shows a preview") { player.previewImage != nil }
    let preview = try #require(player.previewImage)
    let shape = Double(preview.width) / Double(preview.height)
    #expect(abs(shape * size.height / size.width - 1) < 0.05)
    #expect(try isLike(try await XVPMedia.thumbnail(file, at: 1), example))
  }

  @Test func aTurnedFilmPlaysToItsEndAndAgain() async throws {
    let file = try film(.right)
    defer { try? FileManager.default.removeItem(at: file) }
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    try await player.open(file, options: options(.engine))
    let theater = try Theater(player)
    defer { theater.close() }
    let duration = try #require(player.duration)
    // How long before its time each picture came, while the clock ran.
    let reserves = Mutex<[Double]>([])
    let own = try #require(player.route as? EngineRoute).stage.pipeline.clock
    let observer = UUID()
    Outputs.pictureObservers.withLock {
      $0[observer] = { picture, clock in
        guard clock === own, clock.rate > 0 else { return }
        let left = (picture.presentationTimeStamp - clock.currentTime()).seconds
        reserves.withLock { $0.append(left) }
      }
    }
    defer { Outputs.pictureObservers.withLock { $0[observer] = nil } }
    for _ in 0..<2 {
      player.play()
      try await wait("plays") { player.status == .playing && player.currentTime > 0.3 }
      let before = await player.statistics()
      try await wait("ends", seconds: duration + 5) { player.status == .ended }
      let after = await player.statistics()
      #expect(after.stalls == before.stalls)
      // What the system drops of them says how busy the computer is, and not the player.
      let shown = reserves.withLock { reserves in
        defer { reserves = [] }
        return reserves
      }
      #expect(shown.count > 60)
      #expect(shown.allSatisfy { $0 > 0 }, "\(shown.min() ?? 0)")
      // The very last picture stays.
      #expect(try await shows(try await example(file, at: duration - 0.02), player))
      try await player.seek(to: 0)
    }
  }

  @Test func aStepThroughATurnedFilmShowsEachPicture() async throws {
    let file = try film(.left)
    defer { try? FileManager.default.removeItem(at: file) }
    let player = Player.undisturbed()
    defer { player.close() }
    try await player.open(file, options: options(.engine))
    let theater = try Theater(player)
    defer { theater.close() }
    try await player.seek(to: 1)
    for direction in [Player.StepDirection.forward, .forward, .backward, .backward, .backward] {
      let time = try #require(try await player.step(direction))
      #expect(try await shows(try await example(file, at: time + 0.001), player), "\(time)")
    }
  }

  @Test func aThumbnailIsUpright() async throws {
    for pose in Pose.allCases {
      let file = try film(pose)
      defer { try? FileManager.default.removeItem(at: file) }
      let image = try await XVPMedia.thumbnail(file, at: 1)
      #expect(CGSize(width: image.width, height: image.height) == pose.size)
      #expect(try isLike(image, try await example(file, at: 1)), "\(pose)")
    }
  }
}
