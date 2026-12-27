import Foundation

/// XVP owns the sample transport. AVKit owns native controls. Match the
/// action vocabulary in packages/xvp-web/src/labels.ts, including fallback.
struct ControlLabels {
  private let locale: Locale
  private let language: String
  let unavailable: String
  let play, pause, replay: String
  let mute, unmute, seek: String
  let live, goLive, enterPip, exitPip: String
  let loading: String
  let showControls, hideControls, dismiss: String
  private let strings: PlaybackStrings

  init(_ locale: Locale) {
    self.locale = locale
    language = locale.language.languageCode?.identifier ?? "en"
    // Preserve the transport's original fallback for callers using other locales.
    strings = PlaybackStrings(
      ["fr", "es", "ar"].contains(language) ? locale : Locale(identifier: "en"))
    unavailable = strings("transport.unavailable")
    play = strings("transport.play")
    pause = strings("transport.pause")
    replay = strings("transport.replay")
    mute = strings("transport.mute")
    unmute = strings("transport.unmute")
    seek = strings("transport.seek")
    live = strings("transport.live")
    goLive = strings("transport.goLive")
    enterPip = strings("transport.enterPip")
    exitPip = strings("transport.exitPip")
    showControls = strings("transport.showControls")
    hideControls = strings("transport.hideControls")
    dismiss = strings("transport.dismiss")
    loading = strings("transport.loading")
  }

  func transport(playing: Bool, ended: Bool) -> String {
    playing ? pause : (ended ? replay : play)
  }

  /// What a button says that goes back, or forward if there are more than zero seconds.
  func skip(by seconds: TimeInterval) -> String {
    let isBack = seconds < 0
    let value = abs(seconds)
    let amount = value.formatted(.number.precision(.fractionLength(0...1)).locale(locale))
    return String(
      format: strings("transport.\(isBack ? "back" : "forward").\(form(value))"), amount)
  }

  private func form(_ value: Double) -> String {
    if language == "ar" {
      if value == 2 { return "two" }
      if (3...10).contains(value.truncatingRemainder(dividingBy: 100)) { return "few" }
    }
    return value == 1 || (language == "fr" && value < 2) ? "one" : "other"
  }

  func position(_ elapsed: String, _ duration: String) -> String {
    String(format: strings("transport.separator"), elapsed, duration)
  }

  /// Where a viewer is in a source. The window of a live stream moves all the time, so there it
  /// is how far behind they are.
  func place(_ time: TimeInterval, in timeline: MediaTimeline) -> String {
    let range = timeline.seekableRange
    guard timeline.isLive else {
      return position(
        Stamp.text(time - range.lowerBound, locale: locale),
        Stamp.text(range.upperBound - range.lowerBound, locale: locale))
    }
    guard time < timeline.liveEdge - 5 else { return live }
    let behind = Stamp.text(range.upperBound - time, locale: locale)
    return String(format: strings("transport.fromLive"), behind)
  }

  func failure(_ reason: String) -> String {
    ["fr", "es", "ar"].contains(language) ? strings("transport.pipUnavailable") : reason
  }

  #if os(tvOS)
    func buffered(_ seconds: Double, locale: Locale) -> String {
      let fraction = seconds > 0 && seconds < 1
      let value = seconds.rounded(.down)
      let amount = value.formatted(.number.locale(locale))
      if fraction { return strings("transport.fraction") }
      return String(format: strings("transport.buffered.\(form(value))"), amount)
    }
  #endif
}
