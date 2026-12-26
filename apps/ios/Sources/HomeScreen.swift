import SwiftUI
import UniformTypeIdentifiers
import XVP

/// Open a file or an address, or go on with something from before.
struct HomeScreen: View {
  let library: Library
  let downloads: Downloads
  @State private var playing: Library.Entry?
  @State private var isPickingFile = false
  @State private var isEnteringAddress = false

  var body: some View {
    NavigationStack {
      List {
        Section {
          OpenButtons(isPickingFile: $isPickingFile, isEnteringAddress: $isEnteringAddress)
        }
        .listRowBackground(Color.clear)
        .listRowInsets(EdgeInsets())
        if !downloads.items.isEmpty {
          Section("Downloads") {
            ForEach(downloads.items) { item in
              Button {
                open(item.url)
              } label: {
                DownloadRow(item: item)
              }
            }
            .onDelete { for item in $0.map({ downloads.items[$0] }) { item.remove() } }
          }
        }
        if library.entries.isEmpty {
          if let sample = Bundle.main.url(forResource: "night-signal", withExtension: "mp4") {
            Section("Try it") {
              Button("Night Signal", systemImage: "film") { open(sample) }
            }
          }
        } else {
          Section("Recent") {
            ForEach(library.entries) { entry in
              Button {
                playing = entry
              } label: {
                EntryRow(title: entry.title, isFile: entry.isFile, progress: entry.progress)
              }
              .swipeActions(edge: .leading) {
                if let url = entry.url, !entry.isFile, downloads.item(for: url) == nil {
                  Button("Download", systemImage: "arrow.down") {
                    downloads.add(url, title: entry.title)
                  }
                  .tint(.deepGreen)
                }
              }
            }
            .onDelete { library.remove(at: $0) }
          }
        }
      }
      .scrollContentBackground(.hidden)
      .background(Backdrop())
      .toolbar {
        ToolbarItem(placement: .principal) {
          Image("FlowLogo").resizable().scaledToFit().frame(height: 26).accessibilityLabel("XVP")
        }
      }
      .navigationBarTitleDisplayMode(.inline)
    }
    .fullScreenCover(item: $playing) { entry in
      // Without this, a film that another application opens gets the player of the last one.
      PlayerScreen(entry: entry, library: library, downloads: downloads).id(entry.id)
    }
    .fileImporter(isPresented: $isPickingFile, allowedContentTypes: [.movie, .audio, .data]) {
      if let url = try? $0.get() { open(url) }
    }
    .sheet(isPresented: $isEnteringAddress) {
      AddressSheet { open($0) }.presentationDetents([.medium])
    }
    .onOpenURL { open($0) }
  }

  private func open(_ url: URL) {
    isEnteringAddress = false
    playing = library.add(url)
  }
}

extension Downloads {
  func item(for url: URL) -> Item? { items.first { $0.url == url } }
}

private struct Backdrop: View {
  var body: some View {
    LinearGradient(colors: [.deepGreen, .black], startPoint: .topLeading, endPoint: .center)
      .ignoresSafeArea()
  }
}

private struct OpenButtons: View {
  @Binding var isPickingFile: Bool
  @Binding var isEnteringAddress: Bool

  var body: some View {
    HStack(spacing: 12) {
      Button {
        isPickingFile = true
      } label: {
        Label("Open file", systemImage: "folder").frame(maxWidth: .infinity, minHeight: 36)
      }
      .buttonStyle(.borderedProminent)
      .foregroundStyle(.deepGreen)
      Button {
        isEnteringAddress = true
      } label: {
        Label("Open address", systemImage: "link").frame(maxWidth: .infinity, minHeight: 36)
      }
      .buttonStyle(.bordered)
    }
    .font(.body.weight(.semibold))
    .controlSize(.large)
  }
}

private struct EntryRow: View {
  let title: String
  let isFile: Bool
  let progress: Double?

  var body: some View {
    HStack(spacing: 14) {
      Image(systemName: isFile ? "film" : "globe").foregroundStyle(.tint).frame(width: 24)
      VStack(alignment: .leading, spacing: 6) {
        Text(title).lineLimit(1).foregroundStyle(.white)
        if let progress { ProgressView(value: progress) }
      }
      Spacer(minLength: 0)
      Image(systemName: "play.fill").font(.footnote).foregroundStyle(.secondary)
        .accessibilityHidden(true)
    }
    .contentShape(.rect)
  }
}

private struct AddressSheet: View {
  let open: (URL) -> Void
  @State private var text = ""
  @FocusState private var hasFocus: Bool
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    let address = Result { try MediaAddress.url(from: text) }
    NavigationStack {
      Form {
        Section {
          TextField("https://", text: $text)
            .keyboardType(.URL)
            .textContentType(.URL)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .submitLabel(.go)
            .focused($hasFocus)
            .onSubmit { submit(address) }
        } footer: {
          if case .failure(let refusal) = address, !text.isEmpty {
            Text(refusal.localizedDescription).foregroundStyle(.red)
          } else {
            Text("A film, a song or a stream: MP4, Matroska, HLS, DASH and more.")
          }
        }
      }
      .navigationTitle("Open address")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel", role: .cancel) { dismiss() }
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("Open") { submit(address) }.disabled((try? address.get()) == nil)
        }
      }
      .onAppear { hasFocus = true }
    }
  }

  private func submit(_ address: Result<URL, any Error>) {
    guard let url = try? address.get() else { return }
    dismiss()
    open(url)
  }
}
