import AVFoundation

/// One way to play a source. The player shows whatever its route says.
///
/// A route is made for one source and never used again after ``close()``.
@MainActor protocol Route: AnyObject {
  var kind: PlaybackRoute { get }
  var status: PlaybackStatus { get }
  var timeline: MediaTimeline? { get }
  /// Whether the source goes on while it is watched. A broadcast does and has no timeline.
  var isLive: Bool { get }
  var info: MediaInfo { get }
  var tracks: [MediaTrack] { get }
  /// The tracks that are playing. An adaptive stream changes them by itself.
  var playing: [MediaTrack.Kind: MediaTrack.ID] { get }
  /// The tracks that the viewer chose. The others follow the network and the language.
  var chosen: [MediaTrack.Kind: MediaTrack.ID] { get }
  var cues: [XVPCue] { get }
  var buffered: [Range<TimeInterval>] { get }
  /// Nil until it is known what shows the picture.
  var surface: Surface? { get }
  /// The size of the picture as a viewer sees it, once it is known.
  var pictureSize: CGSize? { get }
  /// Exactly now. This is not observed.
  var position: TimeInterval { get }
  /// The rate of the clock now, or zero while it stands still. This is not observed.
  var actualRate: Double { get }

  func play()
  func pause()
  /// Returns once the picture or the sound of the position is there.
  func seek(to time: TimeInterval) async throws(PlaybackError)
  /// Whether the source can go from picture to picture.
  var canStep: Bool { get }
  /// Go to the next picture or to the one before, and return its time. Nil if there is none.
  func step(_ direction: Player.StepDirection) async throws(PlaybackError) -> TimeInterval?
  func setRate(_ rate: Double)
  func setVolume(_ volume: Float, isMuted: Bool)
  #if os(macOS)
    /// Play the sound on this device. Nil is the default of the system.
    func setAudioOutput(_ watch: MacAudioWatch?) throws
  #endif
  /// Nil leaves the choice to the player, or turns subtitles off.
  func choose(_ track: MediaTrack.ID?, of kind: MediaTrack.Kind)
  func setSubtitleDelay(_ delay: TimeInterval)
  /// Find a small picture of a position, and report it. Nil ends the search.
  func preview(at time: TimeInterval?)
  /// The picture on the screen in its full size, with the subtitles that the route draws
  /// into it.
  func snapshot() async -> CGImage?
  func statistics() async -> PlaybackStatistics
  func close()
  /// Come back once nothing of a closed route reads the source any more.
  func finished() async
}

/// What a view puts on the screen.
@MainActor enum Surface {
  case samples(AVSampleBufferDisplayLayer)
  case system(AVPlayerLayer)

  var layer: CALayer {
    switch self {
    case .samples(let layer): layer
    case .system(let layer): layer
    }
  }
}
