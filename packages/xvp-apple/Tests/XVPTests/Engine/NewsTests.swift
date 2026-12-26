import CoreMedia
import Foundation
import Testing

@testable import XVP

@Suite struct NewsTests {
  @Test func timesCrossTheBridgeWithoutRounding() throws {
    let frame = CMTime(value: 1001, timescale: 30_000)
    let time = try #require(MediaTime(frame))
    #expect(CMTimeCompare(time.time, frame) == 0)
    let sound = try #require(MediaTime(CMTime(value: 1024, timescale: 44_100)))
    #expect(sound.units * 44_100 == 1024 * Int64(MediaTime.scale))
    #expect(MediaTime(seconds: .infinity) == nil)
    #expect(MediaTime(seconds: .nan) == nil)
    #expect(MediaTime(.invalid) == nil)
    #expect(MediaTime(.positiveInfinity) == nil)
    #expect(MediaTime(bridged: .min) == nil)
    #expect(MediaTime(bridged: 0) == .zero)
  }

  @Test func eachKindOfNewsIsRead() throws {
    func read(_ text: String) -> News? { News(json: Data(text.utf8)) }
    guard case .chosen(.sound, 2) = read(#"{"chosen":{"lane":1,"choice":2}}"#) else {
      Issue.record("chosen")
      return
    }
    guard case .date(let date) = read(#"{"date":1e9}"#), date == Date(timeIntervalSince1970: 1e9)
    else {
      Issue.record("date")
      return
    }
    guard case .date(nil) = read(#"{"date":null}"#) else {
      Issue.record("no date")
      return
    }
    guard case .cues(let cues) = read(#"{"cues":[{"start":1,"end":2,"text":"Hi"}]}"#) else {
      Issue.record("cues")
      return
    }
    #expect(cues.first?.text == "Hi")
    guard
      case .failed(let failure) = read(
        #"{"failed":{"code":"http","message":"No.","status":403}}"#)
    else {
      Issue.record("failed")
      return
    }
    #expect(PlaybackError(failure).reason == .refused(status: 403))
    guard case .offer(let offer) = read(Self.offer) else {
      Issue.record("offer")
      return
    }
    #expect(offer.pictures.first?.height == 720)
    #expect(offer.pictures.first?.generated == true)
    #expect(offer.subtitles.first?.service == "CC1")
    #expect(offer.subtitles.first?.translated == true)
    #expect(read(#"{"weather":"fine"}"#) == nil)
    #expect(read("[]") == nil)
  }

  @Test func whatAStreamSaysOfItselfIsRead() throws {
    let event = """
      {"metadata":{"start":12.5,"duration":30,"scheme":"urn:scte:scte35:2014:xml+bin","value":"1",
      "id":"7","attributes":{},"data":"/DA=","title":null}}
      """
    guard case .metadata(let metadata) = News(json: Data(event.utf8)) else {
      Issue.record("metadata")
      return
    }
    #expect(metadata.start == 12.5 && metadata.duration == 30)
    #expect(metadata.data == Data([0xFC, 0x30]))
    let session = """
      {"sessionData":[
      {"id":"com.example.title","language":"de","value":"Nacht","file":null,"raw":false},
      {"id":"com.example.cast","language":"","value":"","file":"https://a.example/c","raw":false},
      {"id":"com.example.any","language":"","value":"","file":"https://a.example/d","raw":true}]}
      """
    guard case .sessionData(let data) = News(json: Data(session.utf8)) else {
      Issue.record("session data")
      return
    }
    let cast = try #require(URL(string: "https://a.example/c"))
    let other = try #require(URL(string: "https://a.example/d"))
    let expected: [SessionData.Content] = [.text("Nacht"), .json(cast), .file(other)]
    #expect(data.compactMap { SessionData($0)?.content } == expected)
  }

  private static let offer = """
    {"offer":{"pictures":[{"bandwidth":800000,"mime":"video/mp4","label":"720p","language":"",
    "description":false,"generated":true,"translated":false,"range":"SDR","width":1280,"height":720,"frameRate":29.97,
    "channels":null}],"sounds":[],"subtitles":[{"label":"English","language":"en",
    "codec":"cea608","forced":false,"generated":false,"translated":true,"service":"CC1"}]}}
    """
}
