import MediaPlayer
import Testing

@testable import XVP

extension CodecTests {
  @Test func nowPlayingTransport() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    let info = MPNowPlayingInfoCenter.default()
    let commands = MPRemoteCommandCenter.shared()
    let saved = commands.pauseCommand.isEnabled
    try await player.open(clip, decoding: .software)
    let token = try #require(XVPNowPlaying(player, title: "Test item", artist: "XVP"))
    defer { token.stop() }
    #expect(XVPNowPlaying(player, title: "Duplicate") == nil)
    try await wait(player) {
      info.nowPlayingInfo?[MPMediaItemPropertyTitle] as? String == "Test item"
    }
    #expect(info.nowPlayingInfo?[MPMediaItemPropertyArtist] as? String == "XVP")
    #expect(
      info.nowPlayingInfo?[MPMediaItemPropertyPlaybackDuration] as? Double == player.duration)
    #expect(info.nowPlayingInfo?[MPNowPlayingInfoPropertyPlaybackRate] as? Double == 0)
    #expect(info.nowPlayingInfo?[MPMediaItemPropertyAssetURL] == nil)
    #expect(commands.pauseCommand.isEnabled)
    let handle = token.handler
    let delivered = await Task.detached { handle(.play) == .success }.value
    #expect(delivered)
    try await wait(player) { player.state == .playing && player.currentTime > 0.1 }
    #if os(macOS)
      #expect(info.playbackState == .playing)
    #endif
    #expect(player.setRate(1.5))
    try await wait(player) {
      info.nowPlayingInfo?[MPNowPlayingInfoPropertyPlaybackRate] as? Double == 1.5
    }
    #expect(handle(.pause) == .success)
    #expect(handle(.position(1)) == .success)
    #expect(handle(.skip(0.5)) == .success)
    try await wait(player) { player.state == .paused && abs(player.currentTime - 1.5) < 0.01 }
    #if os(macOS)
      #expect(info.playbackState == .paused)
    #endif
    let elapsed = try #require(
      info.nowPlayingInfo?[MPNowPlayingInfoPropertyElapsedPlaybackTime] as? Double)
    #expect(abs(elapsed - 1.5) < 0.01)
    #expect(info.nowPlayingInfo?[MPNowPlayingInfoPropertyPlaybackRate] as? Double == 0)
    #expect(handle(.toggle) == .success)
    try await wait(player) { player.state == .playing && player.currentTime > 1.6 }
    token.stop()
    #if os(macOS)
      #expect(info.playbackState == .stopped)
    #endif
    #expect(handle(.pause) == .noActionableNowPlayingItem)
    #expect(player.wantsPlayback)
    #expect(commands.pauseCommand.isEnabled == saved)
    #expect(info.nowPlayingInfo?.isEmpty != false)
  }

  @Test func nowPlayingOwnership() async throws {
    let clip = try #require(Bundle.module.url(forResource: "Clip", withExtension: "mp4"))
    let player = XVPPlayer()
    player.isMuted = true
    defer { player.close() }
    #expect(XVPNowPlaying(player, title: "Idle") == nil)
    try await player.open(clip, decoding: .native)
    #expect(XVPNowPlaying(player, title: "AVKit") == nil)
    try await player.open(clip, decoding: .software)
    #expect(XVPNowPlaying(player, title: "   ") == nil)
    let info = MPNowPlayingInfoCenter.default()
    info.nowPlayingInfo = [MPMediaItemPropertyTitle: "Host"]
    defer { info.nowPlayingInfo = nil }
    #expect(XVPNowPlaying(player, title: "Conflict") == nil)
    #expect(info.nowPlayingInfo?[MPMediaItemPropertyTitle] as? String == "Host")
    info.nowPlayingInfo = nil
    let old = try #require(XVPNowPlaying(player, title: "Old"))
    let saved = old.handler
    for _ in 0..<16 { #expect(saved(.play) == .success) }
    #expect(saved(.play) == .commandFailed)
    try await player.open(clip, decoding: .software)
    #expect(saved(.play) == .noActionableNowPlayingItem)
    #expect(player.state == .paused && !player.wantsPlayback)
    var current = XVPNowPlaying(player, title: "New")
    weak var weakToken: XVPNowPlaying?
    weakToken = current
    try #require(current != nil)
    old.stop()
    #expect(info.nowPlayingInfo?[MPMediaItemPropertyTitle] as? String == "New")
    current = nil
    #expect(weakToken == nil && player.nowPlaying == nil)
    #expect(info.nowPlayingInfo?.isEmpty != false)
    let last = try #require(XVPNowPlaying(player, title: "Final"))
    try await player.shutdown(timeout: .seconds(3))
    #expect(last.handler(.play) == .noActionableNowPlayingItem)
    #expect(info.nowPlayingInfo?.isEmpty != false)
  }
}
