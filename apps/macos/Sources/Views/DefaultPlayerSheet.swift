import SwiftUI

struct DefaultPlayerSheet: View {
  @Environment(\.dismiss) private var dismiss
  @Environment(\.locale) private var locale
  @State private var players = DefaultPlayers()
  @State private var expanded: Set<PlayerFormat.Group> = []
  @State private var query = ""
  @State private var choosing: PlayerFormat?

  private var search: String {
    query.trimmingCharacters(in: .whitespacesAndNewlines.union(CharacterSet(charactersIn: ".")))
  }
  private var busy: Bool { players.applying != nil }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text(.macDefaultPlayer).font(.title2.bold()).accessibilityAddTraits(.isHeader)
      Text(.macFilesOpenInXvp).foregroundStyle(.secondary).fixedSize(
        horizontal: false, vertical: true)
      HStack {
        TextField(text: $query) { Text(.macFormatSearch) }
          .textFieldStyle(.roundedBorder)
        Button {
          query = ""
          players.selectMedia()
        } label: {
          Text(.macAllMedia)
        }
        .help(Text(.macMediaSelectionHelp))
        .disabled(!players.ready)
      }
      .disabled(busy)
      let matching = PlayerFormat.all.filter { format in
        search.isEmpty || format.name.localizedStandardContains(search)
          || localized(title(format.group)).localizedStandardContains(search)
      }
      List {
        ForEach(PlayerFormat.Group.allCases, id: \.self) { group in
          let files = matching.filter { $0.group == group }
          if !files.isEmpty { section(group, files) }
        }
      }
      .listStyle(.inset)
      .toggleStyle(.checkbox)
      .disabled(busy || !players.ready)
      .overlay {
        if !players.ready {
          ProgressView()
        } else if matching.isEmpty {
          ContentUnavailableView.search(text: query)
        }
      }
      .frame(minHeight: 220, idealHeight: 286)
      .border(.separator)
      footer
    }
    .padding(20)
    .frame(minWidth: 420, idealWidth: 500, maxWidth: 620)
    .interactiveDismissDisabled(busy)
    .task { await players.refresh() }
    .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification))
    {
      _ in Task { await players.refresh() }
    }
    .onDisappear { players.stop() }
    .alert(
      players.failure.map { localized(.macChangeStopped($0.name)) } ?? "",
      isPresented: Binding(
        get: { players.failure != nil }, set: { if !$0 { players.failure = nil } })
    ) {
      Button {
        players.failure = nil
      } label: {
        Text(.macClose)
      }
    } message: {
      Text(.macStoppedHelp)
    }
  }

  private func localized(_ text: LocalizedStringResource) -> String {
    var text = text
    text.locale = locale
    return String(localized: text)
  }

  private func title(_ group: PlayerFormat.Group) -> LocalizedStringResource {
    switch group {
    case .video: .macVideo
    case .audio: .macAudio
    case .playlists: .macPlaylists
    case .subtitles: .macSubtitles
    }
  }

  private func selection(_ format: PlayerFormat, bulk: Bool = false) -> Binding<Bool> {
    Binding {
      (players.pending[format.id] ?? players.current[format.id]) == players.app
    } set: { selected in
      if !selected && players.usesXVP(format) {
        if !bulk { choosing = format }
      } else {
        players.select(selected ? players.app : nil, for: format)
      }
    }
  }

  private func section(_ group: PlayerFormat.Group, _ files: [PlayerFormat]) -> some View {
    let open = Binding {
      !search.isEmpty || expanded.contains(group)
    } set: { show in
      if show { expanded.insert(group) } else { expanded.remove(group) }
    }
    let choices = files.map { selection($0, bulk: true) }
    let count = LocalizedStringResource.macPlayerSelection(
      choices.filter(\.wrappedValue).count.formatted(), files.count.formatted())
    return DisclosureGroup(isExpanded: open) {
      ForEach(files) { format in row(format) }
    } label: {
      HStack {
        Toggle(sources: choices, isOn: \.self) {
          VStack(alignment: .leading, spacing: 2) {
            Text(title(group)).fontWeight(.medium)
            if !open.wrappedValue {
              Text(verbatim: group.examples).font(.callout).foregroundStyle(.secondary)
                .lineLimit(1).accessibilityHidden(true)
            }
          }
        }
        .accessibilityLabel(Text(title(group)))
        .accessibilityHint(Text(count))
        .disabled(files.allSatisfy { players.usesXVP($0) && players.pending[$0.id] == nil })
        Spacer()
        Text(count).font(.callout).monospacedDigit().foregroundStyle(.secondary)
          .accessibilityHidden(true)
      }
      .padding(.vertical, 4)
      .accessibilityElement(children: .contain)
    }
  }

  private func row(_ format: PlayerFormat) -> some View {
    let current =
      players.current[format.id].map(DefaultPlayers.name) ?? localized(.macNoDefaultApp)
    return HStack {
      Toggle(isOn: selection(format)) { Text(verbatim: format.name) }.foregroundStyle(.primary)
        .accessibilityHint(Text(.macOpenWithPlayer(current)))
        .popover(
          isPresented: Binding(
            get: { choosing?.id == format.id }, set: { if !$0 { choosing = nil } })
        ) {
          replacements(format)
        }
      Spacer()
      Text(verbatim: current)
      if let target = players.pending[format.id] {
        Image(systemName: "arrow.forward").accessibilityHidden(true)
        Text(verbatim: DefaultPlayers.name(target)).foregroundStyle(.primary)
      }
    }
    .lineLimit(1)
    .foregroundStyle(.secondary)
    .padding(.vertical, 2)
  }

  private func replacements(_ format: PlayerFormat) -> some View {
    let apps = players.alternatives(format)
    return VStack(alignment: .leading, spacing: 10) {
      Text(.macChooseAnotherPlayer(format.name)).font(.headline)
      if apps.isEmpty {
        Text(.macNoOtherApps).fixedSize(horizontal: false, vertical: true)
      } else {
        List(apps, id: \.self) { url in
          Button {
            players.select(url, for: format)
            choosing = nil
          } label: {
            HStack {
              Image(nsImage: NSWorkspace.shared.icon(forFile: url.path))
                .resizable().frame(width: 20, height: 20).accessibilityHidden(true)
              if players.isPrevious(url, for: format) {
                Text(.macRestorePlayer(DefaultPlayers.name(url)))
              } else {
                Text(verbatim: DefaultPlayers.name(url))
              }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(.rect)
          }
          .buttonStyle(.plain)
        }
        .frame(height: min(230, CGFloat(apps.count) * 32 + 10))
      }
    }
    .padding(14).frame(width: 260)
  }

  @ViewBuilder private var footer: some View {
    HStack {
      if let format = players.applying {
        ProgressView().controlSize(.small)
        Text(.macChangingType(format.name))
        Spacer()
        Button {
          players.stop()
        } label: {
          Text(players.stopped ? .macStoppingChanges : .macStopChanges)
        }
        .disabled(players.stopped).keyboardShortcut(.cancelAction)
      } else {
        Text(.macChangeConfirmation)
          .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        Spacer()
        Button {
          dismiss()
        } label: {
          Text(.macCancel)
        }
        .keyboardShortcut(.cancelAction)
        Button {
          Task {
            await players.apply()
            if players.failure == nil && players.pending.isEmpty {
              dismiss()
            } else {
              await players.refresh()
            }
          }
        } label: {
          if players.pending.isEmpty {
            Text(.macApplyFormats)
          } else {
            Text(.macPendingFormats(players.pending.count))
          }
        }
        .keyboardShortcut(.defaultAction)
        .disabled(players.pending.isEmpty)
      }
    }
  }
}
