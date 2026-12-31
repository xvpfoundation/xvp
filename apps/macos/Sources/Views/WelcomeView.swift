import SwiftUI

struct WelcomeView: View {
  private let windows = Windows.shared
  @Environment(\.accessibilityReduceTransparency) private var solid
  @Environment(\.colorSchemeContrast) private var contrast
  let history: History
  var preferences = Preferences.shared
  @State private var choosesFormats = false
  @AppStorage("choseDefaultPlayer") private var choseDefaultPlayer = false
  @State private var selection: URL?
  @State private var query = ""
  @FocusState private var search: Bool

  private var showsHistory: Bool {
    !windows.privateWelcome && preferences.remembersHistory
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
      let stacked = area.size.width < 690
      let compact = stacked && area.size.height < 660
      // Center the two columns together, even on a wide display.
      let half = area.size.width / 2
      let leading = min(half, max(480, half - 80))
      let layout =
        stacked ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 0))
      layout {
        VStack(spacing: 0) {
          launcher(compact: compact)
          if !windows.privateWelcome {
            Button {
              choosesFormats = true
            } label: {
              Text(choseDefaultPlayer ? .macManageFileTypes : .macMakeDefaultPlayer)
                .multilineTextAlignment(.center)
            }
            .buttonStyle(.link)
            .padding(.top, compact ? 4 : 8)
            .padding(.horizontal)
            .padding(.bottom, compact ? 12 : 0)
          }
        }
        .frame(maxWidth: 480)
        .frame(
          width: stacked ? nil : leading,
          height: stacked ? (compact ? (windows.privateWelcome ? 100 : 122) : 380) : nil,
          alignment: .trailing
        )
        .accessibilityElement(children: .contain)
        Divider()
        recent
          .frame(
            maxWidth: 640, maxHeight: stacked ? .infinity : min(area.size.height, recentHeight)
          )
          .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: stacked ? .center : .leading)
          .background {
            if !solid && contrast != .increased { Rectangle().fill(.regularMaterial) }
          }
          .accessibilityElement(children: .contain)
      }
      .frame(width: area.size.width, height: area.size.height)
    }
    .background(Color(nsColor: .windowBackgroundColor))
    .ignoresSafeArea()
    .modifier(MediaDrop(session: nil))
    .sheet(isPresented: $choosesFormats) { DefaultPlayerSheet() }
    .onChange(of: query) { selection = entries.first?.id }
    .onChange(of: showsHistory) {
      query = ""
      selection = nil
    }
    .onChange(of: history.entries.map(\.id)) { if selected == nil { selection = nil } }
  }

  /// A short list stays by the launcher. Searching never moves the field.
  private var recentHeight: CGFloat {
    let count = showsHistory ? history.entries.count : 0
    return max(460, 150 + 54 * CGFloat(count))
  }

  private func launcher(compact: Bool) -> some View {
    let layout = compact ? AnyLayout(HStackLayout(spacing: 8)) : AnyLayout(VStackLayout(spacing: 0))
    let icon: CGFloat = compact ? 44 : 108
    return layout {
      Image(nsImage: NSApp.applicationIconImage)
        .resizable().scaledToFit().frame(width: icon, height: icon)
        .accessibilityHidden(true)
      Text(.macXvp).font(compact ? .title2.bold() : .system(size: 32, weight: .semibold))
        .accessibilityAddTraits(.isHeader)
      if !compact,
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString")
          as? String
      {
        Text(.macVersion(version)).foregroundStyle(.secondary).padding(.top, 2)
      }
      if windows.privateWelcome && !compact {
        PrivateWindowLabel()
          .font(.callout).foregroundStyle(.secondary).padding(.top, 6)
      }
      if compact { Spacer(minLength: 0) }
      let actions =
        compact ? AnyLayout(HStackLayout(spacing: 9)) : AnyLayout(VStackLayout(spacing: 9))
      actions {
        action(.macOpenFile, "folder") {
          Task { await windows.pickFiles(privately: windows.privateWelcome) }
        }.help(Text(.macOpenFilesOrAFolderO))
        action(.macLocationDialog, "network") {
          windows.address(privately: windows.privateWelcome)
        }.help(Text(.macOpenANetworkAddressL))
        action(
          windows.privateWelcome ? .macReturnToStandardWindow : .macOpenPrivateWindow,
          windows.privateWelcome ? "arrow.uturn.backward" : "hand.raised"
        ) {
          windows.privateWelcome.toggle()
        }.help(Text(windows.privateWelcome ? .macReturnToStandardWindow : .macOpenPrivateWindow))
      }
      .labelStyle(LauncherLabel(compact: compact))
      .padding(.top, compact ? 0 : 24)
      .frame(maxWidth: compact ? 156 : 268)
    }
    .padding(.horizontal, 22)
    .padding(.top, compact ? 30 : 0)
    .padding(.bottom, 6)
    .frame(maxWidth: .infinity)
  }

  private struct LauncherLabel: LabelStyle {
    let compact: Bool
    func makeBody(configuration: Configuration) -> some View {
      if compact {
        Label(configuration).labelStyle(.iconOnly).frame(maxWidth: .infinity)
      } else {
        Label(configuration).labelStyle(.titleAndIcon)
      }
    }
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
          symbol: showsHistory ? "clock" : (windows.privateWelcome ? "hand.raised" : "lock"),
          detail: showsHistory
            ? .macRecentHint
            : (windows.privateWelcome
              ? .macPrivateWindowHelp : .macRecentItemsAndPlaybackPositionsWonT)
        ) { EmptyView() }
        .padding(.bottom, 44)
      }
    }
    .padding(.top, 24).padding(.bottom, 12)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .onReceive(NotificationCenter.default.publisher(for: .focusHistory)) { _ in search = true }
  }

  @ViewBuilder private var recentList: some View {
    List(entries, selection: $selection) { item in
      recentRow(item)
    }
    .listStyle(.sidebar).scrollContentBackground(.hidden)
    .accessibilityLabel(Text(.macRecents))
    .contextMenu(forSelectionType: URL.self) { ids in
      if let item = entries.first(where: { ids.contains($0.id) }) {
        Button(openTitle(item), systemImage: canResume(item) ? "play" : "folder") { open(item) }
        if canResume(item) {
          Button(String(localized: .macStartOver), systemImage: "arrow.counterclockwise") {
            open(item, fromStart: true)
          }
        }
        if item.url.isFileURL {
          ShowInFinderButton {
            NSWorkspace.shared.activateFileViewerSelecting([item.url])
          }
        }
        Divider()
        Button(String(localized: .macRemoveFromRecents), systemImage: "minus.circle") {
          windows.forget(item)
        }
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
        Spacer()
        if canResume(selected) {
          Button(String(localized: .macStartOver)) { open(selected, fromStart: true) }
        }
        Button(openTitle(selected)) { open(selected) }
          .keyboardShortcut(.defaultAction)
      }
      .padding(.horizontal, 20)
    }
  }

  private func canResume(_ item: History.Entry) -> Bool {
    preferences.resumes && item.position > 0
  }

  private func openTitle(_ item: History.Entry) -> String {
    String(localized: canResume(item) ? .macResume : .macOpen)
  }

  func recentRow(_ item: History.Entry) -> some View {
    RecentRow(entry: item, preferences: preferences)
      .accessibilityAction { open(item) }
      .accessibilityActions {
        if canResume(item) {
          Button(String(localized: .macStartOver)) { open(item, fromStart: true) }
        }
        Button(String(localized: .macRemoveFromRecents)) { windows.forget(item) }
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
  let preferences: Preferences

  var body: some View {
    HStack(spacing: 10) {
      if preferences.showsPosters && !preferences.hidesSpoilers {
        RecentPoster(entry: entry)
      }
      VStack(alignment: .leading, spacing: 2) {
        Text(entry.title).fontWeight(.medium).lineLimit(1)
          .truncationMode(.middle)
        HStack(spacing: 6) {
          Text(place).lineLimit(1).truncationMode(.head)
          Spacer(minLength: 0)
          if let time = entry.remaining {
            Text(.macTimeRemaining(Timecode.text(time))).monospacedDigit().fixedSize()
              .accessibilityLabel(String(localized: .macTimeRemaining(Timecode.spoken(time))))
          }
        }
        .font(.subheadline).foregroundStyle(.secondary)
      }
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
  @State private var preview: PreviewFrame?
  @State private var picture: CGImage?

  var body: some View {
    ZStack {
      Color.black
      if preview?.url == entry.url, let picture {
        Image(decorative: picture, scale: 1).resizable().scaledToFill()
      } else if let image = Posters.shared.image(for: entry) {
        Image(nsImage: image).resizable().scaledToFill()
      } else {
        Image(systemName: symbol).foregroundStyle(.secondary)
      }
    }
    .frame(width: Self.size.width, height: Self.size.height)
    .contentShape(.rect)
    .onContinuousHover { phase in
      if case .active(let point) = phase,
        let time = entry.preview(at: (point.x / Self.size.width * 20).rounded() / 20)
      {
        preview = PreviewFrame(url: entry.url, time: time)
      } else {
        preview = nil
        picture = nil
      }
    }
    .task(id: preview) {
      guard let preview else { return }
      try? await Task.sleep(for: .milliseconds(90))
      guard !Task.isCancelled else { return }
      let image = await preview.image()
      if !Task.isCancelled { picture = image }
    }
    .onDisappear {
      preview = nil
      picture = nil
    }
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
