import SwiftUI
import XVP

struct PlaylistPanel: View {
  let session: Session
  @State private var selection: Set<PlaybackQueue.Item.ID> = []

  var body: some View {
    let queue = session.queue
    // The queue searches for it, which would take long in each row of a long list.
    let current = queue.currentItem?.id
    ScrollViewReader { scroll in
      List(selection: $selection) {
        ForEach(queue.items) { item in
          PlaylistRow(
            title: item.nowPlaying?.title ?? "", url: item.source.url,
            isCurrent: item.id == current, isPlaying: session.isPlaying)
        }
        .onMove { session.move(from: $0, to: $1) }
        .listRowSeparator(.hidden)
        .listRowBackground(Color.clear)
      }
      .listStyle(.plain)
      .scrollContentBackground(.hidden)
      .contextMenu(forSelectionType: PlaybackQueue.Item.ID.self) { ids in
        if ids.count == 1, let id = ids.first {
          Button("Play") { session.play(id) }
          if let url = queue.items.first(where: { $0.id == id })?.source.url, url.isFileURL {
            Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([url]) }
          }
          Divider()
        }
        if !ids.isEmpty { Button("Remove from Playlist") { remove(ids) } }
      } primaryAction: { ids in
        if let id = ids.first { session.play(id) }
      }
      .onDeleteCommand { remove(selection) }
      .onChange(of: current, initial: true) {
        if let current { scroll.scrollTo(current) }
      }
    }
    PlaylistBar(session: session)
  }

  /// The film that plays stays. Without it, the window would be empty.
  private func remove(_ ids: Set<PlaybackQueue.Item.ID>) {
    let queue = session.queue
    let current = queue.currentItem?.id
    queue.items.removeAll { ids.contains($0.id) && $0.id != current }
    selection = []
  }
}

private struct PlaylistRow: View {
  let title: String
  let url: URL?
  let isCurrent: Bool
  let isPlaying: Bool
  @State private var length: String?

  var body: some View {
    HStack(spacing: 8) {
      Image(systemName: isCurrent ? "waveform" : symbol)
        .symbolEffect(.variableColor.iterative, isActive: isCurrent && isPlaying)
        .foregroundStyle(isCurrent ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
        .frame(width: 18)
      Text(title).lineLimit(1).truncationMode(.middle).fontWeight(isCurrent ? .semibold : .regular)
      Spacer(minLength: 4)
      if let length { Text(length).monospacedDigit().foregroundStyle(.secondary) }
    }
    .font(.callout)
    .padding(.vertical, 2)
    .help(title)
    .task(id: url) {
      if let url, url.isFileURL { length = await MediaLengths.shared.text(of: url) }
    }
    .accessibilityElement(children: .combine)
    .accessibilityAddTraits(isCurrent ? .isSelected : [])
  }

  private var symbol: String {
    guard let url else { return "film" }
    return MediaFiles.isAudio(url) ? "music.note" : "film"
  }
}

private struct PlaylistBar: View {
  let session: Session

  var body: some View {
    let queue = session.queue
    HStack(spacing: 6) {
      Button("Add", systemImage: "plus") { add() }.help("Add files to the playlist")
      Button("Shuffle", systemImage: "shuffle") { session.shuffle() }
        .disabled(queue.items.count - (queue.currentIndex ?? 0) < 3)
        .help("Mix everything after this one")
      Button(repeatTitle, systemImage: queue.repetition == .one ? "repeat.1" : "repeat") {
        session.cycleRepetition()
      }
      .buttonStyle(ControlButtonStyle(isOn: queue.repetition != .off))
      .help(repeatTitle)
      Spacer()
      Text("^[\(queue.items.count) item](inflect: true)").foregroundStyle(.secondary)
    }
    .buttonStyle(ControlButtonStyle())
    .font(.callout)
    .padding(.horizontal, 10).padding(.vertical, 6)
  }

  private var repeatTitle: String {
    switch session.queue.repetition {
    case .off: "Repeat is off"
    case .one: "Repeat This File"
    case .all: "Repeat the Playlist"
    }
  }

  private func add() {
    Task {
      let panel = NSOpenPanel()
      panel.canChooseDirectories = true
      panel.allowsMultipleSelection = true
      panel.prompt = "Add"
      if await panel.begin() == .OK { session.append(panel.urls) }
    }
  }
}

struct ChapterPanel: View {
  let session: Session

  var body: some View {
    let chapters = session.chapters
    if chapters.isEmpty {
      ContentUnavailableView("No Chapters", systemImage: "book.pages")
    } else {
      // It changes with the chapter and not with every tick of the clock.
      ChapterList(session: session, chapters: chapters)
    }
  }
}

private struct ChapterList: View {
  let session: Session
  let chapters: [XVPChapter]
  @State private var current: Double?

  var body: some View {
    ScrollViewReader { scroll in
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 2) {
          ForEach(chapters, id: \.start) { chapter in
            ChapterRow(
              name: Session.name(of: chapter, in: chapters), start: chapter.start,
              isCurrent: chapter.start == current
            ) { session.go(to: chapter) }
          }
        }
        .padding(.horizontal, 8).padding(.bottom, 10)
      }
      .background { ChapterWatch(player: session.player, current: $current) }
      .onChange(of: current, initial: true) { if let current { scroll.scrollTo(current) } }
    }
  }
}

private struct ChapterWatch: View {
  let player: Player
  @Binding var current: Double?

  var body: some View {
    let start = player.info.chapter(at: player.clock.time)?.start
    Color.clear.onChange(of: start, initial: true) { current = start }
  }
}

private struct ChapterRow: View {
  let name: String
  let start: TimeInterval
  let isCurrent: Bool
  let go: () -> Void

  var body: some View {
    Button(action: go) {
      HStack {
        Text(name).lineLimit(2).fontWeight(isCurrent ? .semibold : .regular)
        Spacer()
        Text(Timecode.text(start)).monospacedDigit().foregroundStyle(.secondary)
      }
      .font(.callout)
      .padding(.horizontal, 8).padding(.vertical, 6)
      .background(
        isCurrent ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 8)
      )
      .contentShape(.rect)
    }
    .buttonStyle(.plain)
    .accessibilityAddTraits(isCurrent ? .isSelected : [])
  }
}
