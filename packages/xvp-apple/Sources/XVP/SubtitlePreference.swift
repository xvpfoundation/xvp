import Foundation
import XVPBridge

extension XVPMedia {
  /// Find full captions, or forced-only translations when requested.
  /// Consult up to 32 ordered language tags. Return nil for no match.
  /// Use the returned ID only with the inventory that supplied it.
  public func subtitleTrack(
    preferredLanguages: [String], forcedOnly: Bool = false
  ) -> XVPTrack? {
    let subtitles = tracks.filter { $0.kind == .subtitle }
    let offer = subtitles.map {
      TrackQuestion.Track(language: $0.language, isForced: $0.forced, isDefault: $0.isDefault)
    }
    let languages = Array(preferredLanguages.prefix(32))
    return TrackQuestion.best(offer: offer, languages: languages, forced: forcedOnly)
      .answer.map { subtitles[$0] }
  }
}

/// Which of several tracks suits a viewer best. The core has the rule.
enum TrackQuestion: Encodable {
  struct Track: Encodable {
    let language: String
    var isForced = false
    var isDefault = false
    /// Whether the picture carries them, as on television.
    var isInside = false
  }

  /// The subtitles that are on before the viewer chooses any.
  case first(
    offer: [Track], languages: [String], always: Bool, forcedOnly: Bool, captions: Bool,
    sound: String)
  /// The track in the best of these languages.
  case best(offer: [Track], languages: [String], forced: Bool)

  /// The place in the offer. Nil if none suits.
  var answer: Int? {
    guard let bytes = try? JSONEncoder().encode(self) else { return nil }
    let place = bytes.withUnsafeBytes { raw in
      xvp_apple_v1_pick_track(
        raw.bindMemory(to: UInt8.self).baseAddress, UInt(raw.count))
    }
    return place >= 0 ? Int(place) : nil
  }
}
