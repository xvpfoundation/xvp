import SwiftUI
import UniformTypeIdentifiers
import XVP

/// One film on the whole screen.
struct PlayerScreen: View {
  let entry: Library.Entry
  let library: Library
  let downloads: Downloads
  @State private var player = Player()
  @State private var isPickingSubtitles = false
  @State private var isGone = false
  @State private var subtitleProblem: PlaybackError?
  @State private var scaling = VideoScaling.fit
  @Environment(\.dismiss) private var dismiss
  @Environment(\.scenePhase) private var phase

  var body: some View {
    GeometryReader { screen in
      // The picture may use the whole screen, but nobody can press a button under a corner.
      PlayerView(player) {
        Group {
          if isGone {
            ProblemView(
              title: String(localized: "This file is gone"),
              reason: String(localized: "It was deleted, or its disk is not connected.")
            ) {
              Button("Remove from Recent", role: .destructive) {
                library.remove(entry.id)
                close()
              }
              Button("Close", action: close)
            }
          } else if case .failed(let error) = player.status {
            ProblemView(
              title: String(localized: "Cannot play this"), reason: error.localizedDescription
            ) {
              Button("Try again") { player.play() }
              Button("Close", action: close)
            }
          } else {
            ZStack(alignment: .top) {
              PlayerControls(player)
              TopBar(
                title: player.info.title ?? entry.title, close: close,
                addSubtitles: { isPickingSubtitles = true })
            }
          }
        }
        .safeAreaPadding(screen.safeAreaInsets)
      }
      .ignoresSafeArea()
    }
    .videoScaling(scaling)
    // Pinch to use the whole screen, and back.
    .simultaneousGesture(
      MagnifyGesture().onEnded { scaling = $0.magnification > 1 ? .fill : .fit }
    )
    .background(.black)
    .statusBarHidden()
    .persistentSystemOverlays(.hidden)
    .task { await play() }
    .task {
      // Nobody hears of a flat battery in time.
      while (try? await Task.sleep(for: .seconds(10))) != nil {
        if player.isPlaying { remember() }
      }
    }
    .onChange(of: phase) { remember() }
    .onDisappear { remember() }
    .alert(
      "Cannot add these subtitles",
      isPresented: Binding {
        subtitleProblem != nil
      } set: {
        if !$0 { subtitleProblem = nil }
      },
      presenting: subtitleProblem
    ) { _ in
      Button("OK") {}
    } message: { problem in
      Text(problem.localizedDescription)
    }
    .fileImporter(isPresented: $isPickingSubtitles, allowedContentTypes: [.data]) { result in
      if let url = try? result.get() { Task { await addSubtitles(url) } }
    }
  }

  private func play() async {
    guard let url = entry.url else {
      isGone = true
      return
    }
    // A file outside the application can only be read between these two.
    let isScoped = url.startAccessingSecurityScopedResource()
    defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
    var options = PlaybackOptions()
    if entry.progress != nil { options.start = entry.position }
    player.nowPlaying = NowPlaying(title: entry.title)
    let events = player.events
    do {
      // What was downloaded plays from the disk.
      let source = downloads.item(for: url)?.source ?? MediaSource(url)
      try await player.open(source, options: options, autoplay: true)
    } catch {
      // The view shows everything else that goes wrong.
      isGone = error.reason == .missing
    }
    if let title = player.info.title { player.nowPlaying = NowPlaying(title: title) }
    // This also keeps the file open until the screen goes away.
    for await _ in events { remember() }
  }

  private func addSubtitles(_ url: URL) async {
    let isScoped = url.startAccessingSecurityScopedResource()
    defer { if isScoped { url.stopAccessingSecurityScopedResource() } }
    let name = url.deletingPathExtension().lastPathComponent
    do throws(PlaybackError) {
      let data = (try? Data(contentsOf: url)) ?? Data()
      player.selectedSubtitleTrack = try await player.addSubtitles(data, label: name)
    } catch {
      subtitleProblem = error
    }
  }

  private func remember() {
    guard player.timeline != nil, !player.isLive else { return }
    library.remember(player.currentTime, of: player.duration, for: entry.id)
  }

  private func close() {
    remember()
    player.close()
    dismiss()
  }
}

/// Says why there is no film, and what to do now.
private struct ProblemView<Actions: View>: View {
  let title: String
  let reason: String
  @ViewBuilder let actions: Actions

  var body: some View {
    ContentUnavailableView {
      Label(title, systemImage: "play.slash")
    } description: {
      Text(reason)
    } actions: {
      actions.buttonStyle(.bordered)
    }
  }
}

private struct TopBar: View {
  let title: String
  let close: () -> Void
  let addSubtitles: () -> Void

  var body: some View {
    HStack(spacing: 4) {
      Button("Close", systemImage: "xmark", action: close)
      Text(title).font(.headline).lineLimit(1)
      Spacer(minLength: 0)
      Button("Add subtitles", systemImage: "captions.bubble", action: addSubtitles)
    }
    .labelStyle(.iconOnly)
    .font(.title3.weight(.semibold))
    .foregroundStyle(.white)
    .buttonStyle(TopButtonStyle())
    .shadow(radius: 4)
    .padding(.horizontal, 8).padding(.vertical, 2)
  }
}

/// A small symbol that is easy to hit.
private struct TopButtonStyle: ButtonStyle {
  func makeBody(configuration: Configuration) -> some View {
    configuration.label
      .frame(minWidth: 44, minHeight: 44)
      .contentShape(.rect)
      .opacity(configuration.isPressed ? 0.6 : 1)
  }
}
