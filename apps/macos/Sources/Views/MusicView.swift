import SwiftUI

/// Shows the cover, for sound without a picture.
struct MusicView: View {
  let session: Session
  @Environment(\.titleBarHeight) private var titleBar

  var body: some View {
    let info = session.player.info
    let cover = session.queue.currentItem?.nowPlaying?.artwork
    ZStack {
      MusicBackground(cover: cover)
      VStack(spacing: 14) {
        Cover(image: cover)
        VStack(spacing: 3) {
          Text(info.title ?? session.title).font(.title2.weight(.semibold)).lineLimit(2)
            .multilineTextAlignment(.center)
          if let line = subtitle(info.tags) {
            Text(line).lineLimit(1)
          }
        }
      }
      .padding(.horizontal, 28).padding(.top, titleBar + Layout.margin)
      .padding(.bottom, (session.controlsFrame?.height ?? 90) + 26)
      .accessibilityElement(children: .combine)
    }
    .allowsHitTesting(false)
  }

  private func subtitle(_ tags: [String: String]) -> String? {
    let parts = [tags["artist"], tags["album"]].compactMap(\.self).filter { !$0.isEmpty }
    return parts.isEmpty ? nil : parts.joined(separator: " — ")
  }
}

private struct Cover: View {
  let image: CGImage?

  var body: some View {
    ZStack {
      if let image {
        Image(decorative: image, scale: 1).resizable().aspectRatio(contentMode: .fit)
          .clipShape(.rect(cornerRadius: 12))
      } else {
        RoundedRectangle(cornerRadius: 12).fill(.quaternary)
          .aspectRatio(1, contentMode: .fit)
          .overlay {
            Image(systemName: "music.note").resizable().scaledToFit().foregroundStyle(.tint)
              .scaleEffect(0.25)
          }
      }
    }
    .shadow(color: .black.opacity(0.45), radius: 18, y: 8)
    .frame(maxWidth: 420, maxHeight: 420)
    .accessibilityHidden(true)
  }
}

private struct MusicBackground: View {
  let cover: CGImage?

  var body: some View {
    // An overlay takes no room. The cover is larger than the window, which would grow with it.
    Rectangle().fill(.windowBackground)
      .overlay {
        if let cover {
          Image(decorative: cover, scale: 1).resizable().scaledToFill()
            .blur(radius: 60, opaque: true)
            // Enough for white words over a white cover.
            .overlay(.black.opacity(0.6))
        }
      }
      .clipped()
  }
}
