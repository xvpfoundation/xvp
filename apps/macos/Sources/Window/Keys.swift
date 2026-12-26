import AppKit

/// What a key does in the window of a film, without the keys that the menus have.
nonisolated enum KeyAction: Equatable {
  case togglePlayback
  /// Skip as far as the viewer chose, like the buttons.
  case skip(forward: Bool)
  /// Skip five seconds, as in every player of XVP.
  case nudge(forward: Bool)
  case step(forward: Bool)
  case toStart, toEnd
  /// A share of the film from 0 to 9 tenths.
  case toTenth(Int)
  case volume(up: Bool)
  case fullVolume, noVolume, toggleMute
  case faster, slower, normalSpeed
  case toggleSubtitles, toggleFullScreen, leave
  case nextItem, previousItem

  /// The keys of QuickTime Player, and those that people know from the web.
  init?(key: String, modifiers: NSEvent.ModifierFlags) {
    let modifiers = modifiers.intersection([.command, .option, .control, .shift])
    if modifiers == .option {
      switch key {
      case Self.left: self = .toStart
      case Self.right: self = .toEnd
      case Self.up: self = .fullVolume
      case Self.down: self = .noVolume
      default: return nil
      }
      return
    }
    // Some keyboards need the shift key for a sign.
    guard modifiers.subtracting(.shift).isEmpty else { return nil }
    switch key.lowercased() {
    case " ": self = .togglePlayback
    case "k": self = .togglePlayback
    case Self.left: self = .nudge(forward: false)
    case Self.right: self = .nudge(forward: true)
    case "j": self = .skip(forward: false)
    case "l": self = .skip(forward: true)
    case ",", "<": self = .step(forward: false)
    case ".", ">": self = .step(forward: true)
    case Self.up: self = .volume(up: true)
    case Self.down: self = .volume(up: false)
    case Self.home: self = .toStart
    case Self.end: self = .toEnd
    case Self.pageUp: self = .previousItem
    case Self.pageDown: self = .nextItem
    case "m": self = .toggleMute
    case "f": self = .toggleFullScreen
    case "c": self = .toggleSubtitles
    case "]": self = .faster
    case "[": self = .slower
    case "\\", "=": self = .normalSpeed
    case Self.escape: self = .leave
    case let key:
      guard key.count == 1, let digit = Int(key) else { return nil }
      self = .toTenth(digit)
    }
  }

  /// Whether a key that is held down does it again and again.
  var repeats: Bool {
    switch self {
    case .skip, .nudge, .step, .volume, .faster, .slower: true
    default: false
    }
  }

  private static let left = text(NSLeftArrowFunctionKey)
  private static let right = text(NSRightArrowFunctionKey)
  private static let up = text(NSUpArrowFunctionKey)
  private static let down = text(NSDownArrowFunctionKey)
  private static let home = text(NSHomeFunctionKey)
  private static let end = text(NSEndFunctionKey)
  private static let pageUp = text(NSPageUpFunctionKey)
  private static let pageDown = text(NSPageDownFunctionKey)
  private static let escape = "\u{1b}"

  private static func text(_ key: Int) -> String {
    UnicodeScalar(key).map { String($0) } ?? ""
  }
}
