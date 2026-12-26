import Foundation
import Testing

@testable import XVP

/// What a manifest says besides its media.
@Suite(.serialized, .timeLimit(.minutes(1))) @MainActor struct StreamNewsTests {
  @Test func eventsOfADASHManifestAreToldOnce() async throws {
    let server = try await PlayerSoundTests().dash(
      [("en", false)],
      events: """
        <EventStream schemeIdUri="urn:scte:scte35:2014:xml+bin" timescale="1000">
        <Event presentationTime="1000" duration="2000" id="7">
        <Signal xmlns="http://www.scte.org/schemas/35/2016"><Binary>/DA=</Binary></Signal>
        </Event></EventStream>
        <EventStream schemeIdUri="urn:example:note" value="a">
        <Event presentationTime="6" id="8">Hello</Event></EventStream>
        """)
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    let events = player.events
    try await player.open(server.url.appending(path: "film.mpd"), autoplay: true)
    var told: [TimedMetadata] = []
    for await event in events {
      if case .metadata(let metadata) = event { told.append(metadata) }
      if case .statusChanged(.ended) = event { break }
    }
    #expect(told.map(\.id) == ["7", "8"])
    let ad = try #require(told.first)
    #expect(ad.scheme == "urn:scte:scte35:2014:xml+bin")
    #expect(ad.start == 1 && ad.duration == 2)
    #expect(ad.data == Data([0xFC, 0x30]))
    #expect(told.last?.value == "a" && told.last?.data == Data("Hello".utf8))
  }

  @Test func aMasterTellsOfTheStreamAndOfWhoMadeATrack() async throws {
    var files = try await StreamMaker(duration: 4).files()
    let main = try #require(files["index.m3u8"].flatMap { String(data: $0, encoding: .utf8) })
    let title = #"#EXT-X-SESSION-DATA:DATA-ID="com.example.title""#
    let made = #"CHARACTERISTICS="public.machine-generated,public.translation","#
    files["index.m3u8"] = Data(
      main.replacing("TYPE=AUDIO,", with: "TYPE=AUDIO,\(made)").appending(
        """
        \(title),VALUE="Night",LANGUAGE="en"
        \(title),VALUE="Nacht",LANGUAGE="de"
        #EXT-X-SESSION-DATA:DATA-ID="com.example.cast",URI="cast.json"

        """
      ).utf8)
    let server = try await MediaServer(files)
    let player = Player.undisturbed()
    defer { player.close() }
    player.isMuted = true
    var options = PlaybackOptions()
    options.route = .engine
    try await player.open(server.url.appending(path: "index.m3u8"), options: options)
    let data = player.info.sessionData
    #expect(data.map(\.language) == ["en", "de", ""])
    #expect(data.first?.content == .text("Night"))
    #expect(data.last?.content == .json(server.url.appending(path: "cast.json")))
    #expect(!server.requests.contains { $0.path.contains("cast.json") })
    let sound = try #require(player.audioTracks.first)
    #expect(sound.isMachineGenerated && sound.isTranslation)
  }
}
