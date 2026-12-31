import SwiftUI

/// Keys and gestures that work in the window of a film and are not in the menus.
struct ShortcutsView: View {
  struct Entry: Identifiable {
    let keys: [String]
    let action: String
    var id: [String] { keys }
  }

  static func playbackKeys(_ keys: KeyBindings) -> (navigation: [Entry], playback: [Entry]) {
    func key(_ command: KeyBindings.Command) -> String { keys[command].uppercased() }
    let navigation = [
      Entry(
        keys: [String(localized: .macSpace), key(.play)], action: String(localized: .macPlayOrPause)
      ),
      Entry(keys: ["←", "→"], action: String(localized: .macBackOrForwardSeconds)),
      Entry(
        keys: [key(.backward), key(.forward)], action: String(localized: .macSkipLikeTheButtons)),
      Entry(keys: [",", "."], action: String(localized: .macPreviousOrNextFrame)),
      Entry(keys: ["⌥←", "⌥→"], action: String(localized: .macBeginningOrEnd)),
      Entry(keys: ["0 … 9"], action: String(localized: .macGoToThatTenth)),
      Entry(
        keys: [String(localized: .macPageUp), String(localized: .macPageDown)],
        action: String(localized: .macPreviousOrNextFile)),
      Entry(keys: [key(.previousChapter)], action: String(localized: .macPreviousChapter)),
      Entry(keys: [key(.nextChapter)], action: String(localized: .macNextChapter)),
      Entry(keys: ["⌥⌘J"], action: String(localized: .macBackToPreviousPosition)),
    ]
    let playback = [
      Entry(keys: ["↑", "↓"], action: String(localized: .macVolumeAction)),
      Entry(keys: [key(.mute)], action: String(localized: .macMute)),
      Entry(keys: [key(.slower), key(.faster)], action: String(localized: .macSlowerOrFaster)),
      Entry(keys: [key(.normal)], action: String(localized: .macNormalSpeed)),
      Entry(keys: [key(.captions)], action: String(localized: .macSubtitles)),
      Entry(keys: [key(.fullScreen)], action: String(localized: .macFullScreen)),
      Entry(keys: [key(.loop)], action: String(localized: .macLoopShortcut)),
      Entry(keys: ["⌘F"], action: String(localized: .macFindALine)),
      Entry(keys: ["⎋"], action: String(localized: .macCloseThePanelOrLeaveFullScreen)),
    ]
    return (navigation, playback)
  }

  private static let gestures: [Entry] = [
    Entry(
      keys: [String(localized: .macTwoFingersUpOrDown)], action: String(localized: .macVolumeAction)
    ),
    Entry(
      keys: [String(localized: .macTwoFingersLeftOrRight)],
      action: String(localized: .macMoveThroughTheFilm)),
    Entry(
      keys: [String(localized: .macPinch)], action: String(localized: .macSizeOfTheWindowOrOfThe)),
    Entry(
      keys: [String(localized: .macDoubleTapWithTwoFingers)],
      action: String(localized: .macAsLargeAsTheScreenAndBack)),
    Entry(
      keys: [String(localized: .macHoldTheForwardButton)],
      action: String(localized: .macPlayFastAndFasterIfYouPress)),
    Entry(
      keys: [String(localized: .macWhileYouDrag)],
      action: String(localized: .macDoNotStopAtChaptersOrRound)),
  ]

  @State private var query = ""

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      TextField(String(localized: .macFindAShortcutOrGesture), text: $query)
        .textFieldStyle(.roundedBorder)
      let commands = Self.playbackKeys(Preferences.shared.keys)
      let navigation = matching(commands.navigation)
      let playback = matching(commands.playback)
      let gestures = matching(Self.gestures)
      if navigation.isEmpty && playback.isEmpty && gestures.isEmpty {
        ContentUnavailableView.search(text: query)
      } else {
        ScrollView {
          VStack(alignment: .leading, spacing: 16) {
            if !navigation.isEmpty || !playback.isEmpty {
              HStack(alignment: .top, spacing: 36) {
                if !navigation.isEmpty { column(navigation) }
                if !playback.isEmpty { column(playback) }
              }
              Divider()
            }
            if !gestures.isEmpty {
              Text(String(localized: .macWithATrackpad)).font(.headline)
              column(gestures)
              Divider()
            }
            Text(String(localized: .macTheMenusShowTheirOwnKeys)).font(.callout)
          }
        }
      }
    }
    .scenePadding().frame(width: 732, height: 490)
  }

  private func matching(_ entries: [Entry]) -> [Entry] {
    entries.filter {
      query.isEmpty || $0.action.localizedStandardContains(query)
        || $0.keys.joined(separator: " ").localizedStandardContains(query)
    }
  }

  private func column(_ entries: [Entry]) -> some View {
    Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 9) {
      ForEach(entries) { entry in
        GridRow {
          HStack(spacing: 4) { ForEach(entry.keys, id: \.self) { Key(name: $0) } }
            .layoutDirectionBehavior(.fixed)
            .gridColumnAlignment(.trailing)
          Text(entry.action).fixedSize(horizontal: false, vertical: true)
        }
        .accessibilityElement(children: .combine)
      }
    }
    .frame(maxWidth: .infinity, alignment: .leading)
  }
}

private struct Key: View {
  let name: String

  var body: some View {
    Text(name).font(.callout.weight(.medium)).fixedSize()
      .padding(.horizontal, 7).padding(.vertical, 3)
      .background(.quaternary, in: .rect(cornerRadius: 5))
  }
}

struct ShortcutSettings: View {
  @State private var warning: String?
  let preferences: Preferences
  var body: some View {
    Form {
      Section {
        ForEach(KeyBindings.Command.allCases, id: \.self) { command in
          LabeledContent(title(command)) {
            ShortcutButton(label: title(command), value: preferences.keys[command].uppercased()) {
              key in
              if let key, let other = preferences.keys.conflict(key, for: command) {
                warning = String(localized: .macKeyInUse(title(other)))
              } else if let key, preferences.keys.assign(key, to: command) {
                warning = nil
              } else {
                warning = String(localized: .macReservedKey)
              }
              if let warning { AccessibilityNotification.Announcement(warning).post() }
            }
            .frame(width: 118, height: 24)
          }
        }
        if let warning {
          Label(warning, systemImage: "exclamationmark.triangle")
            .fixedSize(horizontal: false, vertical: true)
        }
      } footer: {
        Text(.macKeyHelp)
      }
      Button(String(localized: .macRestoreDefaults)) {
        preferences.keys = KeyBindings()
        warning = nil
      }
      .disabled(preferences.keys == KeyBindings())
    }
  }

  private func title(_ command: KeyBindings.Command) -> String {
    switch command {
    case .faster: String(localized: .macFaster)
    case .slower: String(localized: .macSlower)
    case .normal: String(localized: .macNormalSpeed)
    case .nextChapter: String(localized: .macNextChapter)
    case .previousChapter: String(localized: .macPreviousChapter)
    case .loop: String(localized: .macLoopShortcut)
    case .play: String(localized: .macPlayOrPause)
    case .mute: String(localized: .macMute)
    case .captions: String(localized: .macSubtitles)
    case .fullScreen: String(localized: .macFullScreen)
    case .backward: String(localized: .macSkipBackward(preferences.skip))
    case .forward: String(localized: .macSkipForward(preferences.skip))
    }
  }
}

/// Only the button that is listening receives the next key. The field editor keeps its own keys.
private struct ShortcutButton: NSViewRepresentable {
  let label: String
  let value: String
  let apply: (String?) -> Void

  func makeNSView(context: Context) -> Recorder {
    let button = Recorder()
    button.bezelStyle = .rounded
    button.target = button
    button.action = #selector(Recorder.begin)
    return button
  }

  func updateNSView(_ button: Recorder, context: Context) {
    button.apply = apply
    button.value = value
    button.setAccessibilityLabel(label)
    button.showValue()
  }

  final class Recorder: NSButton {
    var apply: (String?) -> Void = { _ in }
    var value = ""
    private var listening = false
    override var acceptsFirstResponder: Bool { true }

    func showValue() {
      title = listening ? String(localized: .macPressKeys) : value
      setAccessibilityValue(title)
    }

    @objc func begin() {
      guard window?.makeFirstResponder(self) == true else { return }
      listening.toggle()
      showValue()
    }

    override func resignFirstResponder() -> Bool {
      listening = false
      showValue()
      return super.resignFirstResponder()
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
      if listening, window?.firstResponder === self, event.type == .keyDown {
        keyDown(with: event)
        return true
      }
      return super.performKeyEquivalent(with: event)
    }

    override func keyDown(with event: NSEvent) {
      guard listening else { return super.keyDown(with: event) }
      if event.specialKey == .tab || event.specialKey == .backTab {
        return super.keyDown(with: event)
      }
      listening = false
      showValue()
      guard event.keyCode != 53 else { return }
      var key = event.charactersIgnoringModifiers ?? ""
      if !key.utf8.allSatisfy({ $0 < 128 }) {
        key = event.characters(byApplyingModifiers: .command) ?? key
      }
      apply(KeyBindings.shortcut(key, modifiers: event.modifierFlags))
    }
  }
}
