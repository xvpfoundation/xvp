import SwiftUI
import XVP

/// Something to play.
struct Film: Identifiable, Hashable {
  let url: URL
  var id: URL { url }

  var title: String { MediaSource(url).suggestedTitle ?? url.absoluteString }

  init(_ url: URL) { self.url = url }
}

struct HomeScreen: View {
  @AppStorage("recent") private var recent = ""
  @State private var playing: Film?
  @State private var isEnteringAddress = false
  @State private var address = ""
  @State private var refusal: MediaAddress.Refusal?

  var body: some View {
    let films = recent.split(separator: "\n").compactMap { URL(string: String($0)).map(Film.init) }
    VStack(alignment: .leading, spacing: 60) {
      Image("FlowLogo").resizable().scaledToFit().frame(height: 60).accessibilityLabel("XVP")
      HStack(spacing: 40) {
        if let sample = Bundle.main.url(forResource: "night-signal", withExtension: "mp4") {
          Button("Play", systemImage: "play.fill") { playing = Film(sample) }
            .accessibilityIdentifier("xvp.library.play")
        }
        Button("Open address", systemImage: "link") { isEnteringAddress = true }
          .accessibilityIdentifier("xvp.library.address")
      }
      if !films.isEmpty {
        RecentFilms(films: films) {
          playing = $0
        } remove: { film in
          remember(films.filter { $0 != film })
        }
      }
      Spacer(minLength: 0)
    }
    .frame(maxWidth: .infinity, alignment: .leading)
    .padding(80)
    .background {
      LinearGradient(colors: [.deepGreen, .black], startPoint: .topLeading, endPoint: .center)
        .ignoresSafeArea()
    }
    // Not for the alerts below: their buttons turn white with the focus, and it is too light there.
    .tint(.brand)
    .fullScreenCover(item: $playing) { PlayerScreen(film: $0).tint(.brand) }
    .alert("Open address", isPresented: $isEnteringAddress) {
      TextField("https://", text: $address).keyboardType(.URL).autocorrectionDisabled()
      Button("Play") {
        do throws(MediaAddress.Refusal) {
          let film = Film(try MediaAddress.url(from: address))
          remember([film] + films.filter { $0 != film }.prefix(9))
          playing = film
        } catch {
          refusal = error
        }
      }
      Button("Cancel", role: .cancel) {}
    }
    .alert(
      "Cannot open this",
      isPresented: Binding {
        refusal != nil
      } set: {
        if !$0 { refusal = nil }
      },
      presenting: refusal
    ) { _ in
      Button("Change it") { isEnteringAddress = true }
      Button("Cancel", role: .cancel) {}
    } message: { refusal in
      Text(refusal.localizedDescription)
    }
  }

  private func remember(_ films: [Film]) {
    recent = films.map(\.url.absoluteString).joined(separator: "\n")
  }
}

private struct RecentFilms: View {
  let films: [Film]
  let play: (Film) -> Void
  let remove: (Film) -> Void

  var body: some View {
    VStack(alignment: .leading, spacing: 24) {
      Text("Recent").font(.headline).foregroundStyle(.secondary)
      ScrollView(.horizontal) {
        HStack(spacing: 40) {
          ForEach(films) { film in
            Button {
              play(film)
            } label: {
              Text(film.title).lineLimit(2).frame(width: 340, height: 120)
            }
            .contextMenu {
              Button("Remove from Recent", role: .destructive) { remove(film) }
            }
          }
        }
        .padding(.vertical, 30)
      }
      .scrollClipDisabled()
    }
  }
}
