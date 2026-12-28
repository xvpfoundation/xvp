import Foundation
import Testing

@testable import XVP

#if os(macOS)
  import AppKit
#endif

struct ControlLabelsTests {
  @Test(arguments: ["fr-CA", "es-MX", "de-DE", "nl-NL"])
  func unsupportedLanguagesUseEnglish(_ region: String) {
    let locale = Locale(identifier: region)
    let labels = ControlLabels(locale)
    #expect(labels.play == "Play")
    #expect(labels.position("0:02", "1:00") == "0:02 of 1:00")
    #expect(labels.failure("Unavailable") == "Unavailable")
    #expect(MenuLabels(locale).subtitles == "Subtitles")
    #expect(
      ErrorLabels.text(.network, locale) == ErrorLabels.text(.network, Locale(identifier: "en")))
  }

  @Test(arguments: [
    ("en", "Track 1", "described"), ("de", "Track 1", "described"),
    ("ar-EG", "المسار ١", "وصف صوتي"), ("nl", "Track 1", "described"),
  ])
  func trackNames(language: String, title: String, note: String) {
    var track = MediaTrack(id: .init(kind: .audio, index: 0))
    let locale = Locale(identifier: language)
    #expect(track.name(in: locale) == title)
    track.language = "fr"
    track.describesVideo = true
    #expect(track.name(in: locale).hasSuffix("(\(note))"))
  }

  @Test func regionalLanguageAndFallback() {
    for (region, play, pause, replay, mute, unmute, seek, time) in [
      (
        "ar-EG", "تشغيل", "إيقاف مؤقت", "إعادة التشغيل", "كتم الصوت", "إلغاء كتم الصوت",
        "موضع التشغيل", "0:02 من 1:00"
      ),
      ("en-US", "Play", "Pause", "Replay", "Mute", "Unmute", "Playback position", "0:02 of 1:00"),
    ] {
      let labels = ControlLabels(Locale(identifier: region))
      #expect(labels.transport(playing: false, ended: false) == play)
      #expect(labels.transport(playing: true, ended: false) == pause)
      #expect(labels.transport(playing: false, ended: true) == replay)
      #expect(labels.mute == mute && labels.unmute == unmute && labels.seek == seek)
      #expect(labels.position("0:02", "1:00") == time)
      #expect((labels.failure("Unavailable") == "Unavailable") == (region == "en-US"))
      #expect(labels.enterPip != labels.exitPip && labels.goLive != labels.live)
      #expect(labels.showControls != labels.hideControls && !labels.dismiss.isEmpty)
    }
  }

  @Test(arguments: [
    ("en", -10, "Back 10 seconds"), ("en", 30, "Forward 30 seconds"),
    ("en", 1, "Forward 1 second"), ("nl", 2.5, "Forward 2,5 seconds"),
    ("de", 2.5, "Forward 2,5 seconds"), ("en", -1, "Back 1 second"),
    ("fr", -15, "Back 15 seconds"), ("fr", 1, "Forward 1 second"),
    ("es", -1, "Back 1 second"), ("es", 90, "Forward 90 seconds"),
    ("ar-EG", -10, "رجوع ١٠ ثوانٍ"), ("ar-EG", 15, "تقديم ١٥ ثانية"), ("ar", 2, "تقديم ثانيتين"),
  ])
  func aSkipButtonSaysHowFarItGoes(language: String, seconds: Double, text: String) {
    #expect(ControlLabels(Locale(identifier: language)).skip(by: seconds) == text)
  }

  @Test(arguments: [
    ("en", "0:35 from live", "LIVE", "Loading…"),
    ("fr-CA", "0:35 from live", "LIVE", "Loading…"),
    ("es", "0:35 from live", "LIVE", "Loading…"),
    ("ar", "متأخر عن البث المباشر بـ 0:35", "مباشر", "جارٍ التحميل…"),
  ])
  func aLiveStreamSaysHowFarBehindItIs(
    language: String, behind: String, live: String, loading: String
  ) {
    let labels = ControlLabels(Locale(identifier: language))
    let window = MediaTimeline(seekableRange: 100...160, isLive: true, liveDistance: 6)
    #expect(labels.place(125, in: window) == behind)
    #expect(labels.place(150, in: window) == live)
    #expect(labels.loading == loading)
    let film = MediaTimeline(seekableRange: 0...60, isLive: false, liveDistance: 0)
    #expect(labels.place(2, in: film) == labels.position("0:02", "1:00"))
  }

  @Test @MainActor func aSkipButtonShowsHowFarItGoes() {
    #expect(SkipButton.symbol(for: -30) == "gobackward.30")
    #expect(SkipButton.symbol(for: 15) == "goforward.15")
    // The system has no arrows with these.
    for seconds in [7, 20, 2.5] {
      #expect(SkipButton.symbol(for: -seconds) == "gobackward")
      #expect(SkipButton.symbol(for: seconds) == "goforward")
    }
  }

  #if os(macOS)
    @Test @MainActor func everyArrowExists() {
      for seconds in 1...100 {
        for way in [-1.0, 1] {
          let name = SkipButton.symbol(for: way * Double(seconds))
          #expect(NSImage(systemSymbolName: name, accessibilityDescription: nil) != nil, "\(name)")
        }
      }
    }
  #endif
}
