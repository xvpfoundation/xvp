#if DEBUG && (os(macOS) || targetEnvironment(simulator))
  import SwiftUI
  import Testing

  @testable import XVP

  private let cea = ProcessInfo.processInfo.environment["XVP_CEA"]

  extension CodecTests {
    @Test(.enabled(if: cea != nil), arguments: ["mp4", "ts"])
    func broadcastServices(_ ext: String) async throws {
      let file = URL(filePath: try #require(cea)).appending(path: "services." + ext)
      let player = XVPPlayer()
      player.isMuted = true
      defer { player.close() }
      var options = XVPOptions()
      options.broadcastCaptions = true
      await #expect(throws: XVPError.invalidSource) {
        try await player.open(file, decoding: .native, options: options)
      }
      try await player.open(file, autoplay: true, options: options)
      try await wait(player) { player.currentTime >= 1 }
      player.pause()
      let worker = try #require(player.software).worker
      let time = player.currentTime
      print("XVP CEA ext=\(ext) services=\(player.captionServices) time=\(time)")
      #expect(player.caption == nil && !player.progress.usesVideoToolbox)
      try #require(player.captionServices == ["CC1", "CC4", "SERVICE1", "SERVICE63"])
      var images = Set<Data>()
      for (id, word) in [
        ("CC1", "Hello"), ("CC4", "World"), ("SERVICE1", "Bonjour"), ("SERVICE63", "Salut!"),
      ] {
        try player.selectCaptionService(id)
        print("XVP CEA ext=\(ext) id=\(id) text=\(player.caption ?? "-")")
        #expect(player.caption == word && player.accessibleCaptions == word)
        let overlay = CaptionOverlay(cues: player.activeCues, style: .init(), showsControls: false)
          .frame(width: 350, height: 180).background(.black)
        let raster = try #require(ImageRenderer(content: overlay).cgImage)
        let bytes = try #require(raster.dataProvider?.data) as Data
        #expect(bytes.count >= 350 * 180 * 4)
        #expect(images.insert(bytes).inserted)
        #expect(!player.drawsCaptions && player.activeCues.count == 1)
        #expect(
          player.state == .paused && player.currentTime == time && player.software?.worker == worker
        )
      }
      #expect(throws: XVPError.invalidSource) { try player.selectCaptionService("SERVICE64") }
      #expect(player.caption == "Salut!")
      player.subtitleDelay = 2
      #expect(player.caption == nil)
      player.subtitleDelay = 0
      #expect(player.caption == "Salut!")
      try player.selectCaptionService(nil)
      #expect(player.caption == nil)
      try player.selectCaptionService("CC1")
      player.play()
      try await wait(player) { player.currentTime >= 3.2 }
      #expect(player.caption == nil)
      try await wait(player) { player.currentTime >= 3.9 }
      player.pause()
      #expect(player.caption == "Roll")
      try player.selectCaptionService("SERVICE63")
      #expect(player.caption == nil)
      try await player.seek(to: 2.5)
      try await wait(player) { player.progress.videoFrames > 0 }
      print("XVP CEA ext=\(ext) seek=\(player.currentTime) text=\(player.caption ?? "-")")
      #expect(player.caption == "Salut!")
      try player.selectCaptionService("CC1")
      #expect(player.caption == "Hello")
      try await player.seek(to: 0)
      #expect(player.caption == nil)
      player.close()
      #expect(player.captionService == nil && player.captionServices.isEmpty)
      try await player.open(file, decoding: .software)
      try await player.seek(to: 1.5)
      #expect(player.caption == nil && player.captionServices.isEmpty)
    }

    @Test func broadcastHistory() {
      var history = BroadcastTimeline()
      history.append(.init(reset: true, screens: ["CC1": "Keep"]), at: 0)
      for n in 1...400 {
        history.append(.init(reset: false, screens: ["CC4": String(n)]), at: Double(n))
      }
      history.append(.init(reset: false, screens: ["CC4": ""]), at: 401)
      history.append(.init(reset: true, screens: [:]), at: 402)
      #expect(history.active("CC1", at: 400).first?.text == "Keep")
      #expect(history.active("CC4", at: 400).first?.text == "400")
      #expect(history.active("CC4", at: 400).first?.end == 401)
      #expect(history.active("CC4", at: 401).isEmpty)
      #expect(history.active("CC1", at: 402).isEmpty)
    }
  }
#endif
