import SwiftUI
import XVP

struct PlaylistPanel: View {
  let session: Session
  @Environment(\.undoManager) private var undo
  @State private var selection: Set<PlaybackQueue.Item.ID> = []

  var body: some View {
    let queue = session.queue
    // The queue searches for it, which would take long in each row of a long list.
    let current = queue.currentItem?.id
    if queue.items.isEmpty {
      PanePlaceholder(
        title: .macEmptyPlaylist, symbol: "music.note.list", detail: .macEmptyPlaylistHint
      ) {
        EmptyView()
      }
    } else {
      ScrollViewReader { scroll in
        List(selection: $selection) {
          ForEach(queue.items) { item in
            PlaylistRow(
              title: session.isPrivate
                ? (item.source.url.map(MediaAddress.title) ?? "") : (item.nowPlaying?.title ?? ""),
              url: item.source.url,
              isCurrent: item.id == current, isPlaying: session.isPlaying)
          }
          .onMove { session.move(from: $0, to: $1) }
          .listRowInsets(EdgeInsets(top: 2, leading: 6, bottom: 2, trailing: 6))
          .listRowSeparator(.hidden)
          .listRowBackground(Color.clear)
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .contextMenu(forSelectionType: PlaybackQueue.Item.ID.self) { ids in
          if ids.count == 1, let id = ids.first {
            Button(String(localized: .macPlay), systemImage: "play") { session.play(id) }
            if let index = queue.items.firstIndex(where: { $0.id == id }),
              let here = queue.currentIndex, index != here && index != here + 1
            {
              Button(
                String(localized: .macPlayNext),
                systemImage: "text.line.first.and.arrowtriangle.forward"
              ) {
                session.move(from: IndexSet(integer: index), to: here + 1)
              }
            }
            if let url = queue.items.first(where: { $0.id == id })?.source.url, url.isFileURL {
              ShowInFinderButton {
                NSWorkspace.shared.activateFileViewerSelecting([url])
              }
            }
            Divider()
          }
          if ids.contains(where: { $0 != current }) {
            Button(String(localized: .macRemoveFromPlaylist), systemImage: "minus.circle") {
              remove(ids)
            }
          }
        } primaryAction: { ids in
          if let id = ids.first { session.play(id) }
        }
        .onDeleteCommand { remove(selection) }
        .onChange(of: current, initial: true) {
          if let current { scroll.scrollTo(current) }
        }
      }
    }
    Divider()
    PlaylistBar(session: session)
  }

  private func remove(_ ids: Set<PlaybackQueue.Item.ID>) {
    session.removeItems(ids, undo: undo)
    selection = []
  }
}

private struct PlaylistRow: View {
  let title: String
  let url: URL?
  let isCurrent: Bool
  let isPlaying: Bool
  @State private var length: String?
  @Environment(\.accessibilityReduceMotion) private var reducesMotion

  var body: some View {
    HStack(spacing: 8) {
      Image(systemName: isCurrent ? "waveform" : symbol)
        .symbolEffect(.variableColor.iterative, isActive: isCurrent && isPlaying && !reducesMotion)
        .accessibilityHidden(true)
        .foregroundStyle(isCurrent ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
        .frame(width: 18)
      Text(title).lineLimit(1).truncationMode(.middle).fontWeight(isCurrent ? .semibold : .regular)
      Spacer(minLength: 4)
      if let length { Text(length).monospacedDigit().foregroundStyle(.secondary).fixedSize() }
    }
    .frame(minHeight: 28)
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
      Button(String(localized: .macAdd), systemImage: "plus") { add() }
        .buttonStyle(.bordered)
        .help(String(localized: .macAddFilesToThePlaylist))
      if !session.isPrivate {
        Menu {
          SaveSessionItems(session: session)
        } label: {
          Label(String(localized: .macSaveSession), systemImage: "square.and.arrow.up")
        }
        .menuStyle(.button).menuIndicator(.hidden).labelStyle(.iconOnly)
        .disabled(!session.canSaveSession)
        .help(String(localized: .macSaveSession))
      }
      Spacer()
      Button(String(localized: .macShuffle), systemImage: "shuffle") { session.shuffle() }
        .disabled(queue.items.count - (queue.currentIndex ?? 0) < 3)
        .help(String(localized: .macMixEverythingAfterThisOne))
      Button(repeatTitle, systemImage: queue.repetition == .one ? "repeat.1" : "repeat") {
        session.cycleRepetition()
      }
      .buttonStyle(ControlButtonStyle(isOn: queue.repetition != .off))
      .help(repeatTitle)
    }
    .buttonStyle(ControlButtonStyle())
    .padding(.leading, 16).padding(.trailing, 10).padding(.vertical, 10)
  }

  private var repeatTitle: String {
    switch session.queue.repetition {
    case .off: String(localized: .macRepeatIsOff)
    case .one: String(localized: .macRepeatThisFile)
    case .all: String(localized: .macRepeatThePlaylist)
    }
  }

  private func add() {
    Task {
      let panel = NSOpenPanel()
      panel.canChooseDirectories = true
      panel.allowsMultipleSelection = true
      panel.prompt = String(localized: .macAdd)
      if await panel.begin() == .OK { session.append(panel.urls) }
    }
  }
}

struct ChapterPanel: View {
  let session: Session

  var body: some View {
    let chapters = session.chapters
    if chapters.isEmpty && session.markers.isEmpty {
      PanePlaceholder(
        title: .macNoChapters, symbol: "book.pages",
        detail: session.canMark ? .macBookmarkHint : .macChapterHint
      ) {
        if session.canMark { AddBookmarkButton(session: session) }
      }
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
          BookmarkSection(session: session)
          if !chapters.isEmpty && !session.markers.isEmpty {
            Divider().padding(.vertical, 10)
            Text(.macChapters).font(.headline).accessibilityAddTraits(.isHeader)
              .padding(.horizontal, 8).padding(.bottom, 4)
          }
          ForEach(chapters, id: \.start) { chapter in
            ChapterRow(
              name: Session.name(of: chapter, in: chapters), start: chapter.start,
              isCurrent: chapter.start == current,
              picture: session.chapterPicture(at: chapter.start)
            ) { session.go(to: chapter) }
          }
        }
        .padding(.horizontal, 8).padding(.vertical, 12)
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
  let picture: ChapterPicture?
  let go: () -> Void

  var body: some View {
    Button(action: go) {
      HStack {
        if let picture {
          RoundedRectangle(cornerRadius: 5)
            .fill(.quaternary)
            .frame(width: 48, height: 30)
            .overlay {
              if let image = picture.image {
                Image(decorative: image, scale: 1).resizable().scaledToFill()
              } else {
                Color.clear.task(
                  id: ObjectIdentifier(picture), priority: isCurrent ? .medium : .utility
                ) {
                  // Give the current chapter and the initial scroll to it the first turn.
                  if !isCurrent { await Task.yield() }
                  await picture.load()
                }
              }
            }
            .clipShape(.rect(cornerRadius: 5))
        }
        Text(name).lineLimit(2).fontWeight(isCurrent ? .semibold : .regular)
        Spacer()
        Text(Timecode.text(start)).monospacedDigit().foregroundStyle(.secondary).fixedSize()
      }
      .padding(.horizontal, 8).padding(.vertical, 6)
      .background(
        isCurrent ? AnyShapeStyle(.quaternary) : AnyShapeStyle(.clear), in: .rect(cornerRadius: 8)
      )
      .contentShape(.rect)
    }
    .buttonStyle(.plain)
    .help(name)
    .accessibilityLabel(name)
    .accessibilityValue(Timecode.spoken(start))
    .accessibilityAddTraits(isCurrent ? .isSelected : [])
  }
}
