import Foundation
import Testing

@testable import XVP

extension CodecTests {
  @Test(.enabled(if: ProcessInfo.processInfo.environment["XVP_TEST_NIGHT"] != nil))
  func retireReverseWindow() async throws {
    let file = try #require(ProcessInfo.processInfo.environment["XVP_TEST_NIGHT"])
    let movie = URL(fileURLWithPath: file)
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    var options = XVPOptions()
    options.hardware = false
    for action in 0..<4 {
      try await player.open(movie, decoding: .software, options: options)
      try await player.seek(to: 8.125)
      let reversing = Task { try await player.playReverse(speed: 2) }
      try await wait(player) {
        player.isReversing && player.currentTime <= 7.876 && player.requestedPosition == nil
      }
      let start = ContinuousClock.now
      switch action {
      case 0:
        try await player.seek(to: 10.25)
        try await wait(player) { player.progress.firstVideoTime != nil }
        let landed = try #require(player.progress.firstVideoTime)
        #expect(abs(landed - 10.25) < 0.001)
      case 1:
        let position = player.currentTime
        player.play()
        try await wait(player) {
          player.state == .playing && player.currentTime > position + 0.2
            && player.progress.audioBuffers > 0
        }
      case 2:
        try await player.open(clip, decoding: .software, options: options)
        try await wait(player) { player.progress.firstVideoTime != nil }
        let landed = try #require(player.progress.firstVideoTime)
        #expect(abs(landed) < 0.001)
      default:
        try await player.shutdown(timeout: .seconds(2))
      }
      await #expect(throws: CancellationError.self) { try await reversing.value }
      let elapsed = start.duration(to: .now)
      print("XVP RETIRE REVERSE action=\(action) elapsed=\(elapsed)")
      #expect(!player.isReversing && elapsed < .seconds(2))
      try await player.shutdown(timeout: .seconds(2))
    }
  }

  @Test func reverseResumeAndRelease() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    for action in 0..<4 {
      try await player.open(clip, decoding: .software)
      try await player.seek(to: 2)
      let reader = try #require(player.software)
      let task = Task { try await player.playReverse(speed: 0.5) }
      try await wait(player) {
        reader.reverseOnly && reader.videoFrames > 0 && player.requestedPosition == nil
      }
      #expect(reader.needsAudioRefill && player.progress.audioBuffers == 0)
      let from = player.currentTime
      switch action {
      case 0:
        player.pause()
        try await Task.sleep(for: .milliseconds(300))
        let next = try #require(try await player.stepForward())
        #expect(abs(next - from - 1.0 / 24) < 0.001)
      case 1:
        player.play()
        try await wait(player) { player.state == .playing && player.currentTime > from + 0.15 }
        #expect(player.progress.audioBuffers > 0 && !reader.needsAudioRefill)
      case 2:
        try await player.seek(to: 0.75)
        #expect(abs(player.currentTime - 0.75) < 0.001)
      default:
        try await player.shutdown(timeout: .seconds(2))
        #expect(player.state == .idle)
      }
      await #expect(throws: CancellationError.self) { try await task.value }
      #expect(!player.isReversing)
      try await player.shutdown(timeout: .seconds(2))
    }
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func reverseAcrossSyncSample(_ path: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))

    if let file = ProcessInfo.processInfo.environment["XVP_TEST_NIGHT"] {
      try await checkBoundary(URL(fileURLWithPath: file), path, frame: 192)
    }
    try await checkBoundary(clip, path, frame: 24)
  }

  private func checkBoundary(_ file: URL, _ path: XVPPlayer.Decoding, frame: Int) async throws {
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    var options = XVPOptions()
    options.hardware = false
    try await player.open(file, decoding: path, options: options)
    try await player.seek(to: Double(frame + 3) / 24)
    for index in stride(from: frame + 2, through: frame - 4, by: -1) {
      let position = try #require(try await player.stepBackward())
      let expected = Double(index) / 24
      try #require(abs(position - expected) < 0.001)
      if path == .software {
        try await wait(player) { player.progress.firstVideoTime != nil }
        let first = try #require(player.progress.firstVideoTime)
        try #require(abs(first - expected) < 0.001)
      }
    }

    try await player.seek(to: Double(frame + 3) / 24)
    let stream = player.events()
    #if os(iOS)
      let initial = footprint() ?? 0
      var peak = initial
      let sampling = Task { @MainActor in
        while !Task.isCancelled {
          peak = max(peak, footprint() ?? 0)
          try await Task.sleep(for: .milliseconds(20))
        }
      }
      defer { sampling.cancel() }
      let cpuStart = clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID)
    #endif
    let started = ContinuousClock.now
    try await player.playReverse(speed: 2)
    let elapsed = started.duration(to: .now)
    #if os(iOS)
      let cpu = Double(clock_gettime_nsec_np(CLOCK_PROCESS_CPUTIME_ID) - cpuStart) / 1e6
      sampling.cancel()
    #endif
    try await player.shutdown(timeout: .seconds(3))
    var count = 0
    for await event in stream {
      if case .seeked(let requested, let landed) = event.kind {
        let expected = Double(frame + 2 - count) / 24
        try #require(abs(requested - expected) < 0.001 && abs(landed - expected) < 0.001)
        count += 1
      }
      if case .finished = event.kind { break }
    }
    #expect(count == frame + 3)
    #if os(iOS)
      print(
        "XVP BOUNDARY \(path) frames=\(count) elapsed=\(elapsed) cpuMs=\(cpu) initial=\(initial) peak=\(peak) closed=\(footprint() ?? 0)"
      )
    #endif
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software], [0.5, 2.0])
  func reversePictures(_ decoding: XVPPlayer.Decoding, _ speed: Double) async throws {
    let url = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(url, decoding: decoding)
    try await player.seek(to: 0.92)
    let events = player.events()
    let start = ContinuousClock.now
    try await player.playReverse(speed: speed)
    let elapsed = start.duration(to: .now)
    #expect(elapsed >= .seconds(0.92 / speed - 0.01))
    #expect(elapsed < .seconds(0.92 / speed + 1))
    #expect(!player.isReversing && player.state == .paused)
    #expect(player.currentTime < 0.001 && !player.wantsPlayback)
    try await player.shutdown(timeout: .seconds(3))
    var positions: [Double] = []
    for await event in events {
      if case .seeked(let requested, let landed) = event.kind {
        #expect(abs(requested - landed) < 0.001)
        positions.append(landed)
      }
      if case .finished = event.kind { break }
    }
    let expected = [0.68, 0.44, 0.40, 0.24, 0.16, 0.04, 0.0]
    #expect(positions.count == expected.count)
    for (actual, target) in zip(positions, expected) {
      #expect(abs(actual - target) < 0.001)
    }
    print("XVP REVERSE \(decoding) speed=\(speed) duration=\(elapsed) landings=\(positions)")
  }

  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func reverseControl(_ decoding: XVPPlayer.Decoding) async throws {
    let url = try #require(Bundle.module.url(forResource: "Variable", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    player.isMuted = true
    try await player.open(url, decoding: decoding)
    for speed in [Double.nan, 0, -1, 2.01] {
      await #expect(throws: XVPError.seekUnavailable) { try await player.playReverse(speed: speed) }
    }
    for action in 0..<5 {
      try await player.seek(to: 0.92)
      let task = Task { try await player.playReverse(speed: 0.5) }
      try await wait(player) { player.isReversing }
      #expect(throws: XVPError.seekUnavailable) { try player.follow(group: UUID()) }
      await #expect(throws: XVPError.seekUnavailable) { try await player.playReverse() }
      switch action {
      case 0: task.cancel()
      case 1: player.pause()
      case 2: try await player.seek(to: 0.16)
      case 3: player.interruption(began: true, resume: false)
      default: try await player.open(url, decoding: decoding)
      }
      await #expect(throws: CancellationError.self) { try await task.value }
      #expect(!player.isReversing && !player.wantsPlayback)
      let target = action == 4 ? 0.0 : (action == 2 ? 0.16 : 0.92)
      #expect(abs(player.currentTime - target) < 0.001)
    }
  }
}
