import Testing

@testable import XVP

struct SubtitlePreferenceTests {
  @Test func orderedSubtitleLanguages() {
    func track(
      _ id: Int32, _ language: String, kind: XVPTrack.Kind = .subtitle,
      preferred: Bool = false, forced: Bool = false
    ) -> XVPTrack {
      XVPTrack(
        id: id, kind: kind, codec: "", language: language, title: "", width: 0, height: 0,
        channels: 0, sampleRate: 0, selected: false, isDefault: preferred, forced: forced,
        describesVideo: nil)
    }
    let media = XVPMedia(
      tracks: [
        track(0, "fr-CA", kind: .audio), track(1, "eng", preferred: true),
        track(2, "fra", preferred: true), track(3, "fr-CA"), track(4, "fr-ca"),
        track(5, "fr-FR", forced: true), track(6, "zh-Hant"), track(7, "und"),
        track(8, "pt--BR"), track(9, "en-AU"), track(10, "pt-BR-invalid"),
      ], chapters: [], duration: nil, live: false)
    func pick(_ languages: [String], forced: Bool = false) -> Int32? {
      media.subtitleTrack(preferredLanguages: languages, forcedOnly: forced)?.id
    }
    #expect(pick(["FR_ca"]) == 3)
    #expect(pick(["fr-FR", "eng"]) == 2)
    #expect(pick(["es", "en-AU"]) == 9)
    #expect(pick(["fr-CA"], forced: true) == 5)
    #expect(pick(["en"], forced: true) == nil)
    #expect(pick(["zh-TW"]) == 6)
    #expect(pick(["zh-Hans"]) == nil)
    #expect(pick([]) == nil)
    #expect(pick(["und", "", "eng\u{0}", "en-", "fr/CA"]) == nil)
    // What follows the region does not count.
    #expect(pick(["pt"]) == 10)
    #expect(pick(["fr-CA-u-ca-gregory"]) == 3)
    #expect(pick(Array(repeating: "de", count: 32) + ["en"]) == nil)
  }
}
