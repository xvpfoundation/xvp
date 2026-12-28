import SwiftUI

struct WelcomeView: View {
  private let windows = Windows.shared
  let history: History
  @State private var selection: URL?
  @State private var query = ""
  @FocusState private var search: Bool

  private var showsHistory: Bool {
    !windows.privateWelcome && Preferences.shared.remembersHistory
  }

  private var entries: [History.Entry] {
    guard showsHistory else { return [] }
    guard !query.isEmpty else { return history.entries }
    return history.entries.filter {
      $0.title.localizedStandardContains(query)
        || $0.url.lastPathComponent.localizedStandardContains(query)
    }
  }

  private var selected: History.Entry? {
    guard let selection else { return nil }
    return entries.first { $0.id == selection }
  }

  var body: some View {
    GeometryReader { area in
      HStack(spacing: 0) {
        launcher.frame(width: area.size.width * 0.51)
          .accessibilityElement(children: .contain)
        Divider()
        recent.accessibilityElement(children: .contain)
      }
    }
    .background(Color(nsColor: .windowBackgroundColor))
    .ignoresSafeArea()
    .modifier(MediaDrop(session: nil))
    .onChange(of: query) { selection = entries.first?.id }
    .onChange(of: showsHistory) {
      query = ""
      selection = nil
    }
    .onChange(of: history.entries.map(\.id)) { if selected == nil { selection = nil } }
  }

  private var launcher: some View {
    VStack(spacing: 0) {
      Image(nsImage: NSApp.applicationIconImage)
        .resizable().scaledToFit().frame(width: 108, height: 108)
        .accessibilityHidden(true)
      Text(.macXvp).font(.system(size: 32, weight: .semibold)).accessibilityAddTraits(.isHeader)
      if let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString")
        as? String
      {
        Text(.macVersion(version)).foregroundStyle(.secondary).padding(.top, 2)
      }
      VStack(spacing: 9) {
        action(.macOpenFile, "folder") {
          Task { await windows.pickFiles(privately: windows.privateWelcome) }
        }.help(Text(.macOpenFilesOrAFolderO))
        action(.macLocationDialog, "network") {
          windows.address(privately: windows.privateWelcome)
        }.help(Text(.macOpenANetworkAddressL))
        action(
          windows.privateWelcome ? .macReturnToStandardWindow : .macOpenPrivateWindow,
          windows.privateWelcome ? "arrow.uturn.backward" : "lock"
        ) {
          windows.privateWelcome.toggle()
        }
      }
      .padding(.top, 24)
      .frame(maxWidth: 268)
      .padding(.horizontal, 22)
    }
    .padding(.bottom, 6)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private func action(
    _ title: LocalizedStringResource, _ symbol: String, perform: @escaping () -> Void
  ) -> some View {
    Button(action: perform) {
      Label {
        Text(title).multilineTextAlignment(.leading)
      } icon: {
        Image(systemName: symbol).frame(width: 20)
      }
      .labelStyle(.titleAndIcon)
      .frame(maxWidth: .infinity, minHeight: 25, alignment: .leading)
      .padding(.horizontal, 5)
      .contentShape(.rect)
    }
    .controlSize(.large)
    .buttonStyle(.bordered)
  }

  private var recent: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text(.macRecents).font(.title3.bold()).accessibilityAddTraits(.isHeader)
        .padding(.horizontal, 20)
      if showsHistory && !history.entries.isEmpty {
        TextField(String(localized: .macSearchRecentItems), text: $query)
          .textFieldStyle(.roundedBorder).focused($search)
          .onSubmit { if let item = selected ?? entries.first { open(item) } }
          .onExitCommand { if query.isEmpty { search = false } else { query = "" } }
          .padding(.horizontal, 20)
        if entries.isEmpty {
          ContentUnavailableView.search(text: query)
        } else {
          recentList
        }
      } else {
        PanePlaceholder(
          title: showsHistory
            ? .macNoRecentFiles : (windows.privateWelcome ? .macPrivateWindow : .macHistoryOff),
          symbol: showsHistory ? "clock" : "lock",
          detail: showsHistory ? .macRecentHint : .macRecentItemsAndPlaybackPositionsWonT
        ) { EmptyView() }
        .padding(.bottom, 44)
      }
    }
    .padding(.top, 24).padding(.bottom, 12)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .background(.regularMaterial)
    .onReceive(NotificationCenter.default.publisher(for: .focusHistory)) { _ in search = true }
  }

  @ViewBuilder private var recentList: some View {
    List(entries, selection: $selection) { item in
      RecentRow(entry: item)
        .accessibilityAction { open(item) }
        .accessibilityAction(named: Text(.macStartOver)) { open(item, fromStart: true) }
        .accessibilityAction(named: Text(.macRemoveFromRecents)) { windows.forget(item) }
    }
    .listStyle(.sidebar).scrollContentBackground(.hidden)
    .accessibilityLabel(Text(.macRecents))
    .contextMenu(forSelectionType: URL.self) { ids in
      if let item = entries.first(where: { ids.contains($0.id) }) {
        Button(String(localized: .macOpen)) { open(item) }
        if item.position > 0 {
          Button(String(localized: .macStartOver)) { open(item, fromStart: true) }
        }
        if item.url.isFileURL {
          Button(String(localized: .macShowInFinder)) {
            NSWorkspace.shared.activateFileViewerSelecting([item.url])
          }
        }
        Divider()
        Button(String(localized: .macRemoveFromRecents)) { windows.forget(item) }
      }
    } primaryAction: { ids in
      if let item = entries.first(where: { ids.contains($0.id) }) { open(item) }
    }
    .onDeleteCommand { if let selected { windows.forget(selected) } }
    .onKeyPress(.return) {
      guard let selected else { return .ignored }
      open(selected)
      return .handled
    }
    if let selected {
      HStack {
        if selected.position > 0 && Preferences.shared.resumes {
          Text(
            .macResumePosition(Timecode.text(selected.position), Timecode.text(selected.duration))
          )
          .font(.caption).monospacedDigit().foregroundStyle(.secondary)
        }
        Spacer()
        Button(
          selected.position > 0 && Preferences.shared.resumes
            ? String(localized: .macResume) : String(localized: .macOpen)
        ) { open(selected) }
      }
      .padding(.horizontal, 20)
    }
  }

  private func open(_ item: History.Entry, fromStart: Bool = false) {
    Task { await windows.open(item, fromStart: fromStart) }
  }
}

extension Notification.Name {
  static let focusHistory = Notification.Name("XVP.focusHistory")
}

private struct RecentRow: View {
  let entry: History.Entry

  var body: some View {
    HStack(spacing: 10) {
      if Preferences.shared.showsPosters && !Preferences.shared.hidesSpoilers {
        RecentPoster(entry: entry)
      }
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
        ? Text(
          String(
            localized: .macPercentagePlayed(
              entry.progress.formatted(.percent.precision(.fractionLength(0))))))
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
        .playbackCoordinates()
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
