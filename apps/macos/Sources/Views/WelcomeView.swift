import SwiftUI

/// What the application shows while no film is open.
struct WelcomeView: View {
  @State private var isTargeted = false

  var body: some View {
    HStack(spacing: 0) {
      WelcomeActions().frame(width: 390)
      RecentList(history: .shared).frame(width: 330)
    }
    .frame(height: 430)
    .overlay { if isTargeted { DropFrame() } }
    .ignoresSafeArea()
    .dropDestination(for: URL.self) { urls, _ in
      let urls = urls.filter { MediaAddress.accepts($0) }
      Windows.shared.open(urls)
      return !urls.isEmpty
    } isTargeted: {
      isTargeted = $0
    }
  }
}

private struct WelcomeActions: View {
  var body: some View {
    VStack(spacing: 0) {
      Spacer()
      Image(nsImage: NSApp.applicationIconImage).resizable().frame(width: 128, height: 128)
        .accessibilityHidden(true)
      Text("XVP").font(.largeTitle.bold()).padding(.top, 6)
      Text("Version \(Self.version)").foregroundStyle(.secondary).padding(.top, 1)
      Spacer()
      VStack(spacing: 8) {
        WelcomeButton(title: "Open…", symbol: "folder") {
          Task { await Windows.shared.pickFiles() }
        }
        WelcomeButton(title: "Open Location…", symbol: "link") { Windows.shared.show(.address) }
      }
      .padding(.horizontal, 44).padding(.bottom, 36)
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private static let version =
    Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""
}

private struct WelcomeButton: View {
  let title: LocalizedStringKey
  let symbol: String
  let action: () -> Void

  var body: some View {
    Button(action: action) {
      Label {
        Text(title)
      } icon: {
        Image(systemName: symbol).frame(width: 20)
      }
      .frame(maxWidth: .infinity, alignment: .leading)
    }
    .buttonStyle(.bordered).buttonBorderShape(.roundedRectangle).controlSize(.extraLarge)
  }
}

private struct RecentList: View {
  let history: History
  @State private var selection: History.Entry.ID?

  var body: some View {
    let entries = Array(history.entries.prefix(30))
    ZStack {
      Rectangle().fill(.quinary)
      if entries.isEmpty {
        VStack(spacing: 10) {
          Text("No Recent Films").foregroundStyle(.secondary)
          if let sample = Self.sample {
            Button("Play a Sample") { Windows.shared.open([sample]) }
          }
        }
      } else {
        List(entries, selection: $selection) { RecentRow(entry: $0) }
          .listStyle(.sidebar).scrollContentBackground(.hidden)
          .contextMenu(forSelectionType: History.Entry.ID.self) { ids in
            if let entry = entries.first(where: { ids.contains($0.id) }) {
              Button("Open") { open(entry) }
              if entry.url.isFileURL {
                Button("Show in Finder") {
                  NSWorkspace.shared.activateFileViewerSelecting([entry.url])
                }
              }
              Divider()
              Button("Remove from Recents") { Windows.shared.forget(entry) }
            }
          } primaryAction: { ids in
            if let entry = entries.first(where: { ids.contains($0.id) }) { open(entry) }
          }
          .onDeleteCommand {
            if let entry = entries.first(where: { $0.id == selection }) {
              Windows.shared.forget(entry)
            }
          }
          .onAppear { selection = selection ?? entries.first?.id }
      }
    }
  }

  private static let sample = Bundle.main.url(
    forResource: "Night Signal", withExtension: "mp4")

  private func open(_ entry: History.Entry) { Task { await Windows.shared.open(entry) } }
}

private struct RecentRow: View {
  let entry: History.Entry

  var body: some View {
    HStack(spacing: 10) {
      RecentPoster(entry: entry)
      VStack(alignment: .leading, spacing: 2) {
        Text(entry.title).fontWeight(.medium).lineLimit(1)
          .truncationMode(.middle)
        Text(place).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
          .truncationMode(.head)
      }
      Spacer(minLength: 0)
    }
    .padding(.vertical, 4)
    .help(entry.url.isFileURL ? entry.url.path(percentEncoded: false) : place)
    .accessibilityElement(children: .combine)
    .accessibilityValue(
      entry.progress > 0
        ? Text("\(entry.progress, format: .percent.precision(.fractionLength(0))) played")
        : Text(verbatim: ""))
  }

  private var place: String {
    guard entry.url.isFileURL else { return entry.url.host() ?? "" }
    let folder = entry.url.deletingLastPathComponent().path(percentEncoded: false)
    return (folder as NSString).abbreviatingWithTildeInPath
  }
}

/// A small picture of the film, with a line for how much of it was played.
private struct RecentPoster: View {
  let entry: History.Entry

  private static let size = CGSize(width: 58, height: 34)

  var body: some View {
    ZStack {
      Color.black
      if let image = Posters.shared.image(for: entry) {
        Image(nsImage: image).resizable().scaledToFill()
      } else {
        Image(systemName: symbol).foregroundStyle(.secondary)
      }
    }
    .frame(width: Self.size.width, height: Self.size.height)
    .overlay(alignment: .bottom) {
      if entry.progress > 0 {
        ZStack {
          Rectangle().fill(.black.opacity(0.6))
          Rectangle().fill(.brand).scaleEffect(x: entry.progress, anchor: .leading)
        }
        .frame(height: 3)
      }
    }
    .clipShape(.rect(cornerRadius: 6))
    // A poster is dark by day and by night, like a screen.
    .environment(\.colorScheme, .dark)
    .task(id: PosterID(url: entry.url, hasLength: entry.duration > 0)) {
      await Posters.shared.load(entry)
    }
    .accessibilityHidden(true)
  }

  private struct PosterID: Equatable {
    var url: URL
    var hasLength: Bool
  }

  private var symbol: String {
    if !entry.url.isFileURL { return "network" }
    return MediaFiles.isAudio(entry.url) ? "music.note" : "film"
  }
}
