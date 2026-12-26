import AVFoundation
import Testing

@testable import XVP

#if DEBUG && (os(macOS) || targetEnvironment(simulator))

  // Two independent test processes share only ephemeral encoded messages.
  // Never send a URL, media bytes or credentials in a handoff.
  private let handoffPath = ProcessInfo.processInfo.environment["XVP_HANDOFF"]
  private struct Mailbox {
    let path: URL
    func send<T: Encodable>(_ name: String, _ value: T) throws {
      let url = path.appending(path: name)
      try #require(!FileManager.default.fileExists(atPath: url.path))
      try JSONEncoder().encode(value).write(to: url, options: .atomic)
    }
    func read<T: Decodable & Sendable>(_ name: String, _: T.Type) async throws -> T {
      let end = ContinuousClock.now + .seconds(12)
      let url = path.appending(path: name)
      while !FileManager.default.fileExists(atPath: url.path) {
        guard ContinuousClock.now < end else { throw XVPError.timedOut }
        try await Task.sleep(for: .milliseconds(10))
      }
      return try JSONDecoder().decode(T.self, from: Data(contentsOf: url))
    }
  }

  extension CodecTests {
    @Test(.enabled(if: handoffPath != nil))
    func pairedPlayback() async throws {
      let directory = URL(filePath: try #require(handoffPath))
      let phone = ProcessInfo.processInfo.environment["XVP_PHONE"] == "1"
      let player = XVPPlayer()
      player.isMuted = true
      defer {
        player.close()
        SoftwareOutput.observeSubmission = nil
      }
      let clip = try labURL("/media/mp4-h264-aac.mp4")
      let item = try #require(UUID(uuidString: "03150C68-82F9-4E65-9023-E25AAEE79CD6"))
      for n in 0..<4 {
        let send = phone == n.isMultiple(of: 2)
        let play = n >= 2
        let box = Mailbox(path: directory.appending(path: String(n)))
        try await player.open(clip, decoding: send ? .native : .software)
        if send {
          try await player.seek(to: 1.75)
          try #require(player.setRate(1.25))
          if play {
            player.play()
            try await wait(player) { player.state == .playing && player.currentTime >= 2.05 }
          }
          let request = try await box.read("request", UUID.self)
          let transfer = try player.beginHandoff(item: item, request: request)
          let clock = ContinuousClock.now
          try box.send("offer", transfer.offer)
          let ack = try await box.read("ack", UUID.self)
          let confirmation = try transfer.commit(acknowledging: ack)
          try box.send("confirm", confirmation)
          let position = try await box.read("landed", Double.self)
          let elapsed = clock.duration(to: .now)
          let target = transfer.offer.timeline.position
          print(
            "XVP HANDOFF phone=\(phone) play=\(play) target=\(target) landed=\(position) elapsed=\(elapsed)"
          )
          #expect(player.state == .paused && !player.wantsPlayback)
          #expect(abs(position - target) < 0.05 && elapsed < .seconds(2))
          try box.send("done", true)
        } else {
          let arrival = try player.prepareHandoff(item: item)
          try box.send("request", arrival.request)
          let offer = try await box.read("offer", XVPHandoffOffer.self)
          let probe = MatrixProbe()
          probe.observe(player)
          print(
            "XVP ARRIVAL before stage sender=\(offer.timeline.duration) receiver=\(player.duration ?? -1)"
          )
          let ack = try await arrival.stage(offer)
          try await wait(player) { probe.firstStamp != nil && probe.firstAudio != nil }
          let landed = player.currentTime
          let first = try #require(probe.firstVideo)
          let stamp = try #require(probe.firstStamp)
          let target = offer.timeline.position
          print(
            "XVP ARRIVAL phone=\(phone) play=\(play) target=\(target) video=\(first) stamp=\(stamp) pcm=\(probe.signalSeconds)"
          )
          #expect(player.state == .paused && player.preferredRate == 1.25)
          #expect(abs(first - target) < 0.05 && stamp == Int((first + 0.000001) * 4))
          #expect(probe.signalSeconds > 0)
          try box.send("ack", ack)
          let confirmed = try await box.read("confirm", UUID.self)
          try arrival.activate(confirmed)
          try box.send("landed", landed)
          #expect(player.wantsPlayback == play)
          if play {
            try await wait(player) {
              player.state == .playing && player.currentTime > landed + 0.25
            }
          } else {
            #expect(player.state == .paused)
          }
          try #require(try await box.read("done", Bool.self))
        }
        try await player.shutdown(timeout: .seconds(2))
      }
    }
  }
#endif

extension CodecTests {
  @Test(arguments: [XVPPlayer.Decoding.native, .software])
  func handoffGuards(_ decoding: XVPPlayer.Decoding) async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let a = XVPPlayer()
    let b = XVPPlayer()
    a.isMuted = true
    b.isMuted = true
    defer {
      a.close()
      b.close()
    }
    let item = UUID()
    try await a.open(clip, decoding: decoding)
    try await b.open(clip, decoding: decoding)
    try await a.seek(to: 1.25)
    let wrong = try b.prepareHandoff(item: UUID())
    let other = try a.beginHandoff(item: item, request: wrong.request)
    await #expect(throws: XVPError.invalidSource) { try await wrong.stage(other.offer) }
    other.cancel()
    #expect(a.state == .paused && b.state == .paused)
    #expect(a.syncFollower == nil && b.syncFollower == nil)
    let arrival = try b.prepareHandoff(item: item)
    #expect(throws: XVPError.seekUnavailable) { try b.prepareHandoff(item: item) }
    await #expect(throws: XVPError.invalidSource) { try await arrival.stage(other.offer) }
    a.play()
    try await wait(a) { a.state == .playing && a.currentTime > 1.35 }
    let cancelled = try a.beginHandoff(item: item, request: UUID())
    cancelled.cancel()
    try await wait(a) { a.state == .playing && a.currentTime > 1.45 }
    let transfer = try a.beginHandoff(item: item, request: arrival.request)
    let ack = try await arrival.stage(transfer.offer)
    #expect(!b.wantsPlayback && !a.wantsPlayback)
    await #expect(throws: XVPError.invalidSource) { try await arrival.stage(transfer.offer) }
    #expect(throws: XVPError.invalidSource) { try transfer.commit(acknowledging: UUID()) }
    #expect(throws: XVPError.invalidSource) { try arrival.activate(UUID()) }
    let confirmation = try transfer.commit(acknowledging: ack)
    #expect(throws: CancellationError.self) { try transfer.commit(acknowledging: ack) }
    transfer.cancel()
    #expect(!a.wantsPlayback)
    try arrival.activate(confirmation)
    try await wait(b) {
      b.state == .playing && b.currentTime > transfer.offer.timeline.position + 0.1
    }
    b.pause()
    #expect(throws: XVPError.invalidSource) { try arrival.activate(confirmation) }
    #expect(!b.wantsPlayback)

    for replace in [false, true] {
      let next = try b.prepareHandoff(item: item)
      a.play()
      try await wait(a) { a.state == .playing }
      let pending = try a.beginHandoff(item: item, request: next.request)
      let token = try await next.stage(pending.offer)
      if replace {
        try await a.open(clip, decoding: decoding)
        try await b.open(clip, decoding: decoding)
      } else {
        a.pause()
        try await b.seek(to: 0.5)
      }
      #expect(throws: CancellationError.self) { try pending.commit(acknowledging: token) }
      pending.cancel()
      #expect(throws: CancellationError.self) { try next.activate(next.request) }
      #expect(!a.wantsPlayback && !b.wantsPlayback)
      #expect(abs(b.currentTime - (replace ? 0 : 0.5)) < 0.05)
    }
  }
}
