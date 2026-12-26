import CoreGraphics
import Foundation
import Testing

@testable import XVP

/// What the engine tells about the tracks of a file.
@Suite(.serialized) @MainActor struct FilmTrackTests {
  private func open(_ name: String, _ type: String) async throws -> Player {
    let player = Player.undisturbed()
    player.isMuted = true
    var options = PlaybackOptions()
    options.route = .engine
    let file = try #require(Bundle.module.url(forResource: name, withExtension: type))
    try await player.open(file, options: options)
    #expect(player.activeRoute == .engine)
    return player
  }

  @Test func aMovieKnowsItAllFromItsTable() async throws {
    let player = try await open("Clip", "mp4")
    defer { player.close() }
    let picture = try #require(player.videoTracks.first)
    #expect(picture.size == CGSize(width: 320, height: 180))
    #expect(picture.frameRate == 24)
    #expect(picture.channels == nil)
    #expect(try abs(#require(picture.bitrate) - 613_590) < 1000)
    let sound = try #require(player.audioTracks.first)
    #expect(sound.channels == 1)
    #expect(try abs(#require(sound.bitrate) - 69_398) < 1000)
    #expect(sound.size == nil && sound.frameRate == nil && sound.dynamicRange == nil)
  }

  @Test func aFileWithoutATableTellsWhatItsHeaderSays() async throws {
    let player = try await open("Tracks", "mkv")
    defer { player.close() }
    let picture = try #require(player.videoTracks.first)
    #expect(picture.size == CGSize(width: 128, height: 72))
    #expect(picture.frameRate == 12)
    #expect(player.audioTracks.count == 2)
    for track in player.audioTracks { #expect(track.channels == 1) }
    // It has no such thing in its header, and nobody makes one up.
    for track in player.videoTracks + player.audioTracks { #expect(track.bitrate == nil) }
  }
}
