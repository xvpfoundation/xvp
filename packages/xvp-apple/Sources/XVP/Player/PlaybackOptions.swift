import Foundation
import MediaAccessibility

/// How to play a source. The defaults suit most applications.
public struct PlaybackOptions: Sendable {
  /// Which player does the work. The player picks one that can do what the options ask.
  public var route: PlaybackRoute?
  /// Where to start, in seconds. Nil for the beginning, or for live.
  public var start: TimeInterval?
  /// Leave out pictures that cost more bits per second.
  public var maximumBitrate: Int?
  /// The language to hear as a BCP 47 tag. Nil for the one that the source prefers.
  public var audioLanguage: String?
  /// Whether to prefer sound that tells what happens in the picture. Nil follows the
  /// setting of the system.
  public var prefersAudioDescription: Bool?
  /// The languages of subtitles to show from the start as BCP 47 tags, the best first. An
  /// empty list shows none. Nil follows the settings of the viewer: they can always want
  /// captions, or only those for a language that they do not speak.
  public var subtitleLanguages: [String]?
  /// Seconds to stay behind the newest media of a live stream. Nil for what the service
  /// wants.
  public var liveDistance: TimeInterval?
  /// Seconds of a live stream to keep in memory, from 5 to 120, so that going back needs
  /// no network. The player keeps less if that takes more than its share of the memory of
  /// the device.
  public var liveHistory: Int?
  /// Play the breaks that an HLS stream announces, such as ads, and go on with the stream
  /// after them. ``Player/interstitial`` tells about the one that plays.
  public var playsInterstitials = true
  /// Tell a delivery network how playback goes. Nil tells it nothing. Needs
  /// ``PlaybackRoute/engine``.
  public var clientData: ClientData?
  /// Let a television take the picture over AirPlay, and not only the sound. AVPlayer goes on
  /// for the engine then, at the same place and with the same tracks, until the picture comes
  /// back. ``Player/isPlayingExternally`` tells about it. Only on iPhone and iPad, and only
  /// for sources that AVPlayer plays. The equalizer does not go with it.
  ///
  /// This is off because nobody has tried it with a real television yet, only with a made-up
  /// one. Without it, the picture stays on the device unless ``route`` is
  /// ``PlaybackRoute/system``.
  public var playsVideoOverAirPlay = false
  /// Changes to sound and picture. Any of them needs ``PlaybackRoute/reader``, so a source
  /// does not open if ``route`` asks for another one.
  public var processing = ProcessingOptions()

  public init() {}

  /// The wish of the application, or else the setting of the system. Nil if neither asks.
  var describesPicture: Bool? {
    prefersAudioDescription ?? (Self.systemDescribesPicture ? true : nil)
  }

  private static var systemDescribesPicture: Bool {
    let wishes = MAAudibleMediaCopyPreferredCharacteristics().takeRetainedValue() as? [String]
    return wishes?.contains(MAMediaCharacteristicDescribesVideoForAccessibility as String) == true
  }

  /// Nil leaves it to the route.
  func firstSubtitles(on route: PlaybackRoute) -> FirstSubtitles? {
    if let subtitleLanguages {
      return subtitleLanguages.isEmpty
        ? nil : FirstSubtitles(mode: .always, languages: subtitleLanguages)
    }
    // AVPlayer follows the settings by itself.
    return route == .system ? nil : .ofViewer
  }

  var core: CorePreferences {
    var preferences = CorePreferences()
    preferences.maximumBitrate = UInt64(clamping: maximumBitrate ?? 0)
    preferences.liveDistance = liveDistance.flatMap(MediaTime.init(seconds:))
    preferences.language = audioLanguage ?? ""
    preferences.prefersDescription = describesPicture
    preferences.history = liveHistory.map(UInt32.init(clamping:)) ?? .max
    return preferences
  }
}

/// What a delivery network hears with each request, as Common Media Client Data
/// (CTA-5004): the bitrate, how much media is ahead, whether playback had to wait and more.
public struct ClientData: Sendable, Hashable {
  /// Names what plays, in up to 64 characters.
  public var contentID: String
  /// Names this session of one viewer. Nil makes a new one each time a source opens.
  public var sessionID: String?
  /// Send it in request headers and not in the address. Some networks sign addresses.
  public var usesHeaders: Bool

  public init(contentID: String = "", sessionID: String? = nil, usesHeaders: Bool = false) {
    self.contentID = contentID
    self.sessionID = sessionID
    self.usesHeaders = usesHeaders
  }
}

/// Which player does the work.
public enum PlaybackRoute: Sendable, Hashable, CaseIterable {
  /// The engine of XVP and the decoders of Apple. It plays HLS, DASH, Smooth Streaming,
  /// MP4, Matroska and more.
  case engine
  /// The reader of XVP with decoders of its own. It plays rare formats, and changes sound
  /// and picture.
  case reader
  /// AVPlayer. It plays FairPlay media, and sends video over AirPlay. It sends its own
  /// requests, so ``MediaSource/headers`` and ``MediaSource/prepareRequest`` do not count.
  case system
}
