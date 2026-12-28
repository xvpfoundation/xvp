import SwiftUI
import XVP

/// A download, with a button to stop it for a while and to go on.
struct DownloadRow: View {
  let item: Downloads.Item

  var body: some View {
    HStack(spacing: 14) {
      Image(systemName: symbol).foregroundStyle(.tint).frame(width: 24)
      VStack(alignment: .leading, spacing: 6) {
        Text(item.title ?? item.url.absoluteString).lineLimit(1).foregroundStyle(.white)
        if item.state != .finished { ProgressView(value: item.progress) }
        if let note { Text(note).font(.footnote).foregroundStyle(.secondary) }
      }
      Spacer(minLength: 0)
      button
    }
    .contentShape(.rect)
  }

  private var symbol: String {
    switch item.state {
    case .finished: "checkmark.circle"
    case .failed: "exclamationmark.circle"
    case .waiting, .running, .paused: "arrow.down.circle"
    }
  }

  private var note: String? {
    switch item.state {
    case .waiting: String(localized: "Waits for Wi-Fi")
    case .paused: String(localized: "Paused")
    case .failed(let error): error.localizedDescription
    case .finished: item.receivedBytes.formatted(.byteCount(style: .file))
    case .running: nil
    }
  }

  @ViewBuilder private var button: some View {
    Group {
      switch item.state {
      case .waiting, .running:
        Button("Pause download", systemImage: "pause.fill") { item.pause() }
      case .paused:
        Button("Continue download", systemImage: "arrow.down") { item.resume() }
      case .failed:
        Button("Try again", systemImage: "arrow.clockwise") { item.resume() }
      case .finished:
        Image(systemName: "play.fill").font(.footnote).foregroundStyle(.secondary)
          .accessibilityHidden(true)
      }
    }
    .labelStyle(.iconOnly)
    // Otherwise the whole row is one button.
    .buttonStyle(.borderless)
  }
}
