import AVKit
import Testing

@testable import XVP

extension CodecTests {
  @Test func nativeBackgroundPolicy() async throws {
    let file = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    defer { player.close() }
    #expect(!player.prefersNativeBackgroundAudio)
    #expect(player.output.audiovisualBackgroundPlaybackPolicy == .automatic)
    player.prefersNativeBackgroundAudio = true
    try await player.open(file, decoding: .native)
    #expect(player.output.audiovisualBackgroundPlaybackPolicy == .continuesIfPossible)
    #expect(!player.wantsPlayback)
    player.prefersNativeBackgroundAudio = false
    #expect(player.output.audiovisualBackgroundPlaybackPolicy == .automatic)
    #expect(!player.wantsPlayback)
  }

  @Test func routePickerTracksPlaybackPath() async throws {
    let file = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    try await player.open(file, decoding: .native)
    // A detached SwiftUI host does not mount a route picker in the
    // unhosted simulator suite. Exercise the same AVKit configuration
    // used on creation and updates, then check mounting in the example.
    #if os(macOS)
      _ = NSApplication.shared
    #endif
    let view = XVPRoutePicker(player)
    let picker = AVRoutePickerView(frame: .zero)
    func check(video: Bool) {
      view.control.configure(picker)
      #if os(macOS)
        #expect(picker.player === (video ? player.output : nil))
      #else
        #expect(picker.prioritizesVideoDevices == video)
      #endif
      #expect(!player.isVideoPlayingExternally)
    }
    check(video: true)
    player.allowsExternalVideo = false
    #expect(!player.output.allowsExternalPlayback)
    check(video: false)
    player.allowsExternalVideo = true
    #expect(player.output.allowsExternalPlayback)
    check(video: true)
    try await player.open(file, decoding: .software)
    check(video: false)
    player.play()
    try await wait(player) { player.state == .playing && player.currentTime > 0.1 }
    try await player.open(file, decoding: .native)
    check(video: true)
    #if os(macOS)
      XVPRoutePicker.SystemPicker.dismantleNSView(picker, coordinator: ())
      #expect(picker.player == nil)
    #endif
    player.close()
    #if os(macOS)
      check(video: false)
    #endif
    #expect(!player.isVideoPlayingExternally)
  }
}
