import SwiftUI

/// Keys and gestures that work in the window of a film and are not in the menus.
struct ShortcutsView: View {
  private struct Entry: Identifiable {
    let keys: [String]
    let action: String
    var id: [String] { keys }
  }

  private func key(_ command: KeyBindings.Command) -> String {
    Preferences.shared.keys[command].uppercased()
  }

  private var navigation: [Entry] {
    [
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
    ]
  }
  private var playback: [Entry] {
    [
      Entry(keys: ["↑", "↓"], action: String(localized: .macVolumeAction)),
      Entry(keys: [key(.mute)], action: String(localized: .macMute)),
      Entry(keys: ["[", "]"], action: String(localized: .macSlowerOrFaster)),
      Entry(keys: ["="], action: String(localized: .macNormalSpeed)),
      Entry(keys: [key(.captions)], action: String(localized: .macSubtitles)),
      Entry(keys: [key(.fullScreen)], action: String(localized: .macFullScreen)),
      Entry(keys: ["Esc"], action: String(localized: .macCloseThePanelOrLeaveFullScreen)),
    ]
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
      let navigation = matching(navigation)
      let playback = matching(playback)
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
  let preferences: Preferences
  var body: some View {
    Form {
      Section {
        ForEach(KeyBindings.Command.allCases, id: \.self) { command in
          Picker(
            title(command),
            selection: Binding {
              preferences.keys[command]
            } set: { value in
              preferences.keys.assign(value, to: command)
            }
          ) {
            ForEach(KeyBindings.choices, id: \.self) { letter in
              Text(letter.uppercased()).tag(letter).disabled(
                !preferences.keys.available(letter, for: command))
            }
          }
        }
      } footer: {
        Text(.macKeyHelp)
      }
      Button(String(localized: .macRestoreDefaults)) { preferences.keys = KeyBindings() }
        .disabled(preferences.keys == KeyBindings())
    }
  }

  private func title(_ command: KeyBindings.Command) -> String {
    switch command {
    case .play: String(localized: .macPlayOrPause)
    case .mute: String(localized: .macMute)
    case .captions: String(localized: .macSubtitles)
    case .fullScreen: String(localized: .macFullScreen)
    case .backward: String(localized: .macSkipBackward(preferences.skip))
    case .forward: String(localized: .macSkipForward(preferences.skip))
    }
  }
}
