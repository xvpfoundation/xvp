import Foundation
import Testing

@testable import XVP

/// Which subtitles are on before the viewer chooses any.
@Suite struct FirstSubtitlesTests {
  private func track(_ index: Int, _ language: String, forced: Bool = false) -> MediaTrack {
    var track = MediaTrack(id: .init(kind: .subtitles, index: index))
    track.language = language
    track.isForced = forced
    return track
  }

  private var tracks: [MediaTrack] {
    [track(0, "eng"), track(1, "eng", forced: true), track(2, "spa"), track(3, "fr-CA")]
  }

  private func pick(
    _ mode: FirstSubtitles.Mode, _ languages: [String], sound: String
  ) -> Int? {
    FirstSubtitles(mode: mode, languages: languages).pick(from: tracks, sound: sound)?.id.index
  }

  @Test func aViewerWhoAlwaysWantsCaptionsGetsTheirLanguage() {
    #expect(pick(.always, ["es-MX", "en"], sound: "en") == 2)
    #expect(pick(.always, ["fr"], sound: "en") == 3)
  }

  @Test func subtitlesWithoutALanguageAreBetterThanNone() {
    let tracks = [track(0, "ja"), track(1, "")]
    func pick(_ mode: FirstSubtitles.Mode) -> Int? {
      FirstSubtitles(mode: mode, languages: ["en"]).pick(from: tracks, sound: "ko")?.id.index
    }
    #expect(pick(.always) == 1)
    #expect(pick(.automatic) == nil)
  }

  @Test func whoeverWantsToReadWhatCanBeHeardGetsCaptions() {
    var captions = track(1, "en")
    captions.isInsidePicture = true
    let tracks = [track(0, "en"), captions]
    var wish = FirstSubtitles(mode: .always, languages: ["en"])
    #expect(wish.pick(from: tracks, sound: "en")?.id.index == 0)
    wish.wantsSounds = true
    #expect(wish.pick(from: tracks, sound: "en")?.id.index == 1)
  }

  @Test func scriptsThatSomebodyCannotReadDoNotCount() {
    let tracks = [track(0, "uz-Cyrl"), track(1, "pa-PK"), track(2, "sr-Latn")]
    func pick(_ language: String) -> Int? {
      FirstSubtitles(mode: .always, languages: [language])
        .pick(from: tracks, sound: "en")?.id.index
    }
    #expect(pick("uz") == nil && pick("pa") == nil && pick("sr") == nil)
    #expect(pick("uz-Cyrl-UZ") == 0 && pick("sr-ME") == 2)
  }

  @Test func aTranslationIsForThoseWhoNeedIt() {
    #expect(pick(.automatic, ["en-US"], sound: "ja") == 0)
    #expect(pick(.automatic, ["en-US", "es"], sound: "es") == nil)
    // Nobody knows what is spoken.
    #expect(pick(.automatic, ["es"], sound: "") == nil)
  }

  @Test func theWordsOfAnAlienAreForEverybody() {
    #expect(pick(.forced, ["en"], sound: "en") == 1)
    #expect(pick(.automatic, ["en"], sound: "en") == 1)
    #expect(pick(.forced, ["en"], sound: "es") == nil)
  }

  @Test func theApplicationCanDecide() throws {
    var options = PlaybackOptions()
    #expect(options.firstSubtitles(on: .system) == nil)
    options.subtitleLanguages = ["es"]
    let first = try #require(options.firstSubtitles(on: .system))
    #expect(first.pick(from: tracks, sound: "en")?.id.index == 2)
    options.subtitleLanguages = []
    #expect(options.firstSubtitles(on: .engine)?.pick(from: tracks, sound: "en") == nil)
  }

  @Test func languagesHaveTheShortestTag() {
    #expect(track(0, "spa").language == "es")
    #expect(track(0, "pt-br").language == "pt-BR")
    #expect(track(0, "und").language.isEmpty)
  }

  @Test func viewersReadErrorsInTheirLanguage() {
    let (french, english) = (Locale(identifier: "fr"), Locale(identifier: "en"))
    #expect(ErrorLabels.text(.refused(status: 404), french).contains("404"))
    #expect(ErrorLabels.text(.network, french) != ErrorLabels.text(.network, english))
  }
}
