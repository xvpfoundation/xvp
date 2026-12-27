import AppKit

/// Letter shortcuts are configurable. Navigation, menu modifiers and Space stay reserved.
nonisolated struct KeyBindings: Codable, Equatable {
  enum Command: String, CaseIterable, Codable {
    case play = "k"
    case backward = "j"
    case forward = "l"
    case mute = "m"
    case captions = "c"
    case fullScreen = "f"

    var action: KeyAction {
      switch self {
      case .play: .togglePlayback
      case .backward: .skip(forward: false)
      case .forward: .skip(forward: true)
      case .mute: .toggleMute
      case .captions: .toggleSubtitles
      case .fullScreen: .toggleFullScreen
      }
    }
  }

  private var changes: [String: String] = [:]
  static let choices = "abcdefghijklmnopqrstuvwxyz".map { String($0) }

  subscript(_ command: Command) -> String { changes[command.rawValue] ?? command.rawValue }

  func available(_ letter: String, for command: Command) -> Bool {
    Self.choices.contains(letter)
      && !Command.allCases.contains { $0 != command && self[$0] == letter }
  }

  @discardableResult
  mutating func assign(_ letter: String, to command: Command) -> Bool {
    guard available(letter, for: command) else { return false }
    changes[command.rawValue] = letter == command.rawValue ? nil : letter
    return true
  }

  func action(_ key: String, modifiers: NSEvent.ModifierFlags) -> KeyAction? {
    if modifiers.intersection([.command, .control, .option]).isEmpty,
      Self.choices.contains(key.lowercased())
    {
      return Command.allCases.first { self[$0] == key.lowercased() }?.action
    }
    return KeyAction(key: key, modifiers: modifiers)
  }
}
