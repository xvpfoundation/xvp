import SwiftUI
import XVP

/// One film on the whole screen. Back leaves it.
struct PlayerScreen: View {
  let film: Film
  @State private var player = Player()

  var body: some View {
    PlayerView(player)
      .matchesDisplayMode()
      .ignoresSafeArea()
      .task {
        player.nowPlaying = NowPlaying(title: film.title)
        // The view shows what went wrong.
        try? await player.open(film.url, autoplay: true)
      }
      .onDisappear { player.close() }
  }
}
