import SwiftUI

struct SaveSessionItems: View {
  let session: Session

  var body: some View {
    if !session.isPrivate {
      Button(String(localized: .macSaveSession), systemImage: "square.and.arrow.down") {
        Task { await session.saveSession(playlist: false) }
      }.disabled(!session.canSaveSession)
      Button(String(localized: .macExportPlaylist), systemImage: "list.bullet") {
        Task { await session.saveSession(playlist: true) }
      }.disabled(!session.canSaveSession)
    }
  }
}

struct AddBookmarkButton: View {
  let session: Session

  var body: some View {
    Button(String(localized: .macBookmarkDialog), systemImage: "bookmark") {
      session.beginMarker()
    }
    .buttonStyle(.bordered)
  }
}

struct BookmarkSection: View {
  let session: Session

  var body: some View {
    if let url = session.url, !session.markers.isEmpty {
      Text(.macBookmarks).font(.headline).accessibilityAddTraits(.isHeader)
        .padding(.horizontal, 8).padding(.bottom, 4)
      ForEach(session.markers) { marker in
        HStack(spacing: 8) {
          Button {
            session.seek(to: marker.time)
          } label: {
            HStack {
              Text(marker.name).lineLimit(1).truncationMode(.middle)
              Spacer(minLength: 10)
              Text(Timecode.text(marker.time)).monospacedDigit().foregroundStyle(.secondary)
                .fixedSize()
            }
            .frame(minHeight: 28).contentShape(.rect)
          }
          .buttonStyle(.plain)
          .help(marker.name)
          .accessibilityLabel(marker.name)
          .accessibilityValue(Timecode.spoken(marker.time))
          Button(
            String(localized: .macDeleteBookmark), systemImage: "trash", role: .destructive
          ) {
            session.history.removeMarker(marker, from: url)
          }
          .labelStyle(.iconOnly).buttonStyle(.borderless)
          .help(String(localized: .macDeleteBookmark))
          .accessibilityValue(marker.name)
        }
        .padding(.horizontal, 8)
      }
    }
  }
}
