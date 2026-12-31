import Foundation

/// Writes positions as people read them on a player.
nonisolated enum Timecode {
  /// `1:05`, or `0:01:05` in a film of more than an hour, so that the text keeps its width.
  static func text(_ time: TimeInterval, in duration: TimeInterval? = nil) -> String {
    guard time.isFinite else { return "–:––" }
    let seconds = Int(abs(time).rounded(.down))
    let hasHours = seconds >= 3600 || (duration ?? 0) >= 3600
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60)
    let end = String(format: "%02d", seconds % 60)
    let sign = time <= -1 ? "−" : ""
    return hasHours
      ? sign + "\(hours):" + String(format: "%02d", minutes) + ":" + end
      : sign + "\(minutes):" + end
  }

  static func precise(_ time: TimeInterval, in duration: TimeInterval? = nil) -> String {
    guard time.isFinite else { return text(time) }
    let position = Duration.seconds(time)
    if max(time, duration ?? 0) >= 3600 {
      return position.formatted(
        .time(pattern: .hourMinuteSecond(padHourToLength: 1, fractionalSecondsLength: 1)))
    }
    return position.formatted(
      .time(pattern: .minuteSecond(padMinuteToLength: 1, fractionalSecondsLength: 1)))
  }

  static func remaining(_ seconds: TimeInterval, duration: TimeInterval) -> String {
    text(-seconds, in: duration)
  }

  /// For VoiceOver.
  static func spoken(_ time: TimeInterval, tenths: Bool = false) -> String {
    guard time.isFinite else { return "" }
    if tenths {
      return Duration.seconds(abs(time)).formatted(
        .units(
          allowed: [.hours, .minutes, .seconds], width: .wide, fractionalPart: .show(length: 1)))
    }
    return Duration.seconds(Int(abs(time)))
      .formatted(.units(allowed: [.hours, .minutes, .seconds], width: .wide))
  }
}
