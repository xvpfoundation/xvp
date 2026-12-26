import AVFoundation
import CoreGraphics
import Foundation
import Testing
import XVP

@MainActor
struct ChannelTests {
  private func footprint() throws -> UInt64 {
    var info = task_vm_info_data_t()
    let capacity = MemoryLayout.size(ofValue: info) / MemoryLayout<integer_t>.size
    var count = mach_msg_type_number_t(capacity)
    let result = withUnsafeMutablePointer(to: &info) {
      $0.withMemoryRebound(to: integer_t.self, capacity: capacity) {
        task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count)
      }
    }
    try #require(result == KERN_SUCCESS)
    return info.phys_footprint
  }

  private func color(_ image: CGImage) throws -> [UInt8] {
    let context = try #require(
      CGContext(
        data: nil, width: 1, height: 1, bitsPerComponent: 8,
        bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
    context.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
    let bytes = try #require(context.data).assumingMemoryBound(to: UInt8.self)
    return [bytes[0], bytes[1], bytes[2]]
  }

  // Use the same profile strings as the Web probe. A positive answer is
  // only an AVFoundation prediction. It does not open or decode a sample.
  @Test func nativeProfiles() {
    for (kind, codes) in [
      (
        "video",
        [
          "avc1.42E01E", "av01.0.04M.08", "av02.0000M", "au02.004AH",
          "dvh1.08.06", "dvh1.08.07", "xvp0",
        ]
      ),
      ("audio", ["mp4a.40.2", "ac-4.02.01.03", "mhm1.0x0D", "xvp1"]),
    ] {
      for codec in codes {
        let type = "\(kind)/mp4; codecs=\"\(codec)\""
        let supported = AVURLAsset.isPlayableExtendedMIMEType(type)
        print("XVP PROFILE codec=\(codec) predicted=\(supported)")
        if codec == codes.first { #expect(supported) }
        if codec == codes.last { #expect(!supported) }
      }
    }
  }

  @Test func switchLocalSources() async throws {
    let process = ProcessInfo.processInfo
    let dir = URL(filePath: try #require(process.environment["XVP_CHANNELS"]))
    var sources: [(URL, XVPOptions)] = []
    let names = ["Alpha", "Bravo"]
    for name in names {
      let url = dir.appending(path: name + ".mkv")
      let inventory = try await XVPMedia.inspect(url)
      let tracks = inventory.tracks.filter { $0.kind == .subtitle }
      try #require(tracks.count == 2 && tracks.filter(\.forced).count == 1)
      let matching = inventory.subtitleTrack(preferredLanguages: ["de", "fr-CA"], forcedOnly: true)
      try #require(inventory.subtitleTrack(preferredLanguages: ["fr"]) == nil)
      try #require(inventory.subtitleTrack(preferredLanguages: ["en-US"])?.language == "eng")
      try #require(inventory.subtitleTrack(preferredLanguages: ["en"], forcedOnly: true) == nil)
      let forced = try #require(matching)
      try #require(forced.language == "fra" && !forced.isDefault)
      try #require(tracks.contains { !$0.forced && $0.isDefault && $0.language == "eng" })
      var options = XVPOptions()
      options.hardware = false
      options.subtitleTrack = forced.id
      sources.append((url, options))
    }
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    let baseline = try footprint()
    var peak = baseline
    var timings: [Double] = []
    var audioFirst = 0
    var firstBlue: CGImage?
    for i in 0...32 {
      let index = i % 2
      let (url, options) = sources[index]
      let start = process.systemUptime
      try await player.open(url, autoplay: true, decoding: .software, options: options)
      while player.currentTime < 0.125 || player.progress.videoFrames == 0
        || player.progress.audioBuffers == 0 || player.caption != names[index]
      {
        try #require(process.systemUptime - start < 3 && player.state != .failed)
        try await Task.sleep(for: .milliseconds(5))
      }
      let elapsed = (process.systemUptime - start) * 1000
      try #require(elapsed < 3000 && !player.progress.usesVideoToolbox)
      try #require(
        player.media?.tracks.contains { $0.kind == .subtitle && $0.selected && $0.forced } == true)
      player.pause()
      try await player.seek(to: 0.5)
      let initial = player.progress
      if initial.videoFrames == 0 && initial.audioBuffers > 0 { audioFirst += 1 }
      if i == 0 { print("XVP CHANNEL preSnapshot=\(try footprint())") }
      let picture = await player.snapshot(maximumSize: 160)
      if picture == nil {
        print(
          "XVP MISSING index=\(i) time=\(player.currentTime) state=\(player.state) first=\(initial) now=\(player.progress)"
        )
        try await Task.sleep(for: .milliseconds(250))
        let later = await player.snapshot(maximumSize: 160)
        print("XVP LATER found=\(later != nil) time=\(player.currentTime) now=\(player.progress)")
      }
      let image = try #require(picture)
      if i == 0 { print("XVP CHANNEL postSnapshot=\(try footprint())") }
      try #require(image.width == 160 && image.height == 90)
      if i == 1 { firstBlue = image }
      let rgb = try color(image)
      let primary = index * 2
      try #require(rgb[primary] > 180 && rgb[2 - primary] < 60 && rgb[1] < 60)
      try #require(player.caption == names[index])
      let current = try footprint()
      peak = max(peak, current)
      try #require(peak <= baseline + 96 * 1024 * 1024)
      print(
        "XVP CHANNEL iteration=\(i) name=\(names[index]) ms=\(elapsed) bytes=\(current) rgb=\(rgb)")
      if i > 0 { timings.append(elapsed) }
    }
    try await player.shutdown(timeout: .seconds(2))
    try #require(player.caption == nil && player.media == nil)
    let saved = try color(try #require(firstBlue))
    try #require(saved[2] > 180 && saved[1] < 60 && saved[0] < 60)
    let final = try footprint()
    timings.sort()
    print(
      "XVP CHANNEL n=32 audioFirst=\(audioFirst) p50=\(timings[15]) p95=\(timings[30]) p99=\(timings[31]) baseline=\(baseline) peak=\(peak) final=\(final)"
    )
    try #require(final <= baseline + 32 * 1024 * 1024)
  }
}
