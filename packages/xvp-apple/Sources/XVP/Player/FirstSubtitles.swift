import Foundation
import MediaAccessibility

/// The subtitles that are on before the viewer chooses any.
///
/// They follow what the viewer wants in every application: the setting for captions, and
/// the languages of the device.
struct FirstSubtitles: Equatable {
  enum Mode: Equatable {
    /// Only what everybody has to read, such as the words of an alien.
    case forced
    /// Also a translation, if the viewer does not understand the sound.
    case automatic
    case always
  }

  var mode: Mode
  /// The best first.
  var languages: [String]
  /// Whether those are better that also say what can be heard.
  var wantsSounds = false

  /// What the system says about the viewer.
  static var ofViewer: Self {
    let domain = MACaptionAppearanceDomain.user
    let chosen = MACaptionAppearanceCopySelectedLanguages(domain).takeRetainedValue()
    let mode: Mode =
      switch MACaptionAppearanceGetDisplayType(domain) {
      case .alwaysOn: .always
      case .automatic: .automatic
      default: .forced
      }
    let wishes =
      MACaptionAppearanceCopyPreferredCaptioningMediaCharacteristics(domain)
      .takeRetainedValue() as? [String]
    return Self(
      mode: mode, languages: (chosen as? [String] ?? []) + Locale.preferredLanguages,
      wantsSounds: wishes?.contains(
        MAMediaCharacteristicDescribesMusicAndSoundForAccessibility as String) == true)
  }

  /// The track to begin with, for a sound in this language.
  func pick(from tracks: [MediaTrack], sound: String) -> MediaTrack? {
    let offer = tracks.map {
      TrackQuestion.Track(
        language: $0.language, isForced: $0.isForced, isInside: $0.isInsidePicture)
    }
    let question = TrackQuestion.first(
      offer: offer, languages: languages, always: mode == .always, forcedOnly: mode == .forced,
      captions: wantsSounds, sound: sound)
    return question.answer.map { tracks[$0] }
  }
}
