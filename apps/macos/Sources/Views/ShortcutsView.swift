import SwiftUI

/// Keys and gestures that work in the window of a film and are not in the menus.
struct ShortcutsView: View {
  private struct Entry: Identifiable {
    let keys: [String]
    let action: String
    var id: [String] { keys }
  }

  private static let left: [Entry] = [
    Entry(keys: ["Space", "K"], action: "Play or pause"),
    Entry(keys: ["←", "→"], action: "Back or forward 5 seconds"),
    Entry(keys: ["J", "L"], action: "Skip, like the buttons"),
    Entry(keys: [",", "."], action: "Previous or next frame"),
    Entry(keys: ["⌥←", "⌥→"], action: "Beginning or end"),
    Entry(keys: ["0 … 9"], action: "Go to that tenth"),
    Entry(keys: ["Page Up", "Page Down"], action: "Previous or next file"),
  ]
  private static let right: [Entry] = [
    Entry(keys: ["↑", "↓"], action: "Volume"),
    Entry(keys: ["M"], action: "Mute"),
    Entry(keys: ["[", "]"], action: "Slower or faster"),
    Entry(keys: ["="], action: "Normal speed"),
    Entry(keys: ["C"], action: "Subtitles"),
    Entry(keys: ["F"], action: "Full screen"),
    Entry(keys: ["Esc"], action: "Close the panel or leave full screen"),
  ]

  private static let gestures: [Entry] = [
    Entry(keys: ["Two fingers up or down"], action: "Volume"),
    Entry(keys: ["Two fingers left or right"], action: "Move through the film"),
    Entry(keys: ["Pinch"], action: "Size of the window, or of the picture in full screen"),
    Entry(keys: ["Double-tap with two fingers"], action: "As large as the screen, and back"),
    Entry(
      keys: ["Hold the forward button"], action: "Play fast, and faster if you press harder"),
    Entry(keys: ["⌘ while you drag"], action: "Do not stop at chapters or round sizes"),
  ]

  var body: some View {
    VStack(alignment: .leading, spacing: 16) {
      HStack(alignment: .top, spacing: 36) {
        column(Self.left)
        column(Self.right)
      }
      Divider()
      Text("With a trackpad").font(.headline)
      column(Self.gestures)
      Divider()
      Text("The menus show their own keys.").font(.callout)
    }
    .scenePadding().frame(width: 680)
  }

  private func column(_ entries: [Entry]) -> some View {
    Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 9) {
      ForEach(entries) { entry in
        GridRow {
          HStack(spacing: 4) { ForEach(entry.keys, id: \.self) { Key(name: $0) } }
            .gridColumnAlignment(.trailing)
          Text(entry.action).fixedSize()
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
