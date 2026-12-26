import AppKit
import SwiftUI
import XVP

@main
struct XVPMac: App {
  @NSApplicationDelegateAdaptor(AppDelegate.self) private var delegate
  @State private var playback = DesktopPlayback()

  var body: some Scene {
    Window("XVP", id: "player") {
      PlayerWindow(playback: playback)
    }
    .defaultSize(width: 960, height: 610)
    .commands {
      CommandGroup(replacing: .newItem) {
        Button("Open File…", action: playback.openFile).keyboardShortcut("o")
          .disabled(playback.modal)
        Button("Open URL…") { playback.showingURL = true }
          .keyboardShortcut("l").disabled(playback.modal)
      }
      CommandMenu("Playback") {
        let player = playback.player
        Group {
          Button(player.wantsPlayback ? "Pause" : "Play", action: playback.togglePlayback)
            .keyboardShortcut(.space, modifiers: []).disabled(!playback.canPlay)
          Button("Back 10 Seconds") { playback.skip(-10) }
            .keyboardShortcut(.leftArrow, modifiers: []).disabled(!playback.canSeek)
          Button("Forward 10 Seconds") { playback.skip(10) }
            .keyboardShortcut(.rightArrow, modifiers: []).disabled(!playback.canSeek)
          Button("Next Frame", action: playback.step)
            .keyboardShortcut(".", modifiers: []).disabled(!playback.canStep)
          Divider()
          Button(player.isMuted ? "Unmute" : "Mute") { player.isMuted.toggle() }
            .keyboardShortcut("m", modifiers: [])
          Button("Volume Up") { playback.volume = min(1, playback.volume + 0.05) }
            .keyboardShortcut(.upArrow, modifiers: [])
          Button("Volume Down") { playback.volume = max(0, playback.volume - 0.05) }
            .keyboardShortcut(.downArrow, modifiers: [])
        }
        .disabled(playback.modal)
      }
    }
  }
}

private final class AppDelegate: NSObject, NSApplicationDelegate {
  func applicationDidFinishLaunching(_ notification: Notification) {
    NSApp.setActivationPolicy(.regular)
    NSApp.activate()
  }

  func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

private struct PlayerWindow: View {
  @Bindable var playback: DesktopPlayback
  @State private var targeted = false

  var body: some View {
    let player = playback.player
    VStack(spacing: 0) {
      ZStack {
        Color.black
        XVPPlayerView(player, showsControls: false)
          .allowsHitTesting(false)
          .overlay {
            Color.clear.contentShape(.rect).onTapGesture(count: 2) {
              NSApp.keyWindow?.toggleFullScreen(nil)
            }
            .accessibilityHidden(true)
          }
        if let message = playback.problem ?? player.error?.localizedDescription {
          ContentUnavailableView {
            Label("Playback unavailable", systemImage: "exclamationmark.triangle")
          } description: {
            Text(message)
          } actions: {
            if let source = playback.source {
              Button("Try Again") { playback.select(source.url) }
            }
          }
        } else if player.state == .loading || player.state == .buffering
          || player.state == .reconnecting
        {
          ProgressView(status)
            .padding().background(.ultraThinMaterial, in: .rect(cornerRadius: 12))
            .allowsHitTesting(false)
        } else if playback.source == nil {
          ContentUnavailableView {
            Image(nsImage: NSApp.applicationIconImage)
              .resizable().frame(width: 80, height: 80).accessibilityHidden(true)
            Text("Open a video")
          } description: {
            Text("Drop a file here or open a URL.")
          }
        }
      }
      .overlay {
        if targeted { Rectangle().strokeBorder(.tint, lineWidth: 3).allowsHitTesting(false) }
      }
      Divider()
      PlaybackBar(playback: playback).id(playback.source?.id)
    }
    .environment(\.colorScheme, .dark)
    .frame(minWidth: 640, minHeight: 390)
    .dropDestination(for: URL.self) { urls, _ in
      guard !playback.modal, urls.count == 1, let url = urls.first, url.isFileURL,
        MediaSource.accepts(url)
      else { return false }
      playback.select(url)
      return true
    } isTargeted: {
      targeted = $0
    }
    .navigationTitle(playback.source?.title ?? "XVP")
    .toolbar {
      ToolbarItemGroup(placement: .primaryAction) {
        Button("Open File", systemImage: "folder", action: playback.openFile)
          .help("Open File (⌘O)")
        Button("Open URL", systemImage: "link") { playback.showingURL = true }
          .help("Open URL (⌘L)")
      }
    }
    .alert(
      "Playback",
      isPresented: Binding(
        get: { playback.actionError != nil }, set: { if !$0 { playback.actionError = nil } })
    ) {
      Button("OK", role: .cancel) {}
    } message: {
      Text(playback.actionError ?? "")
    }
    .sheet(isPresented: $playback.showingURL) {
      AddressSheet { playback.select($0) }
    }
    .onOpenURL { playback.select($0) }
    .onAppear { playback.showExample() }
    .task(id: playback.source?.id) {
      if let source = playback.source { await playback.load(source) }
    }
    .onDisappear { playback.close() }
  }

  private var status: String {
    switch playback.player.state {
    case .reconnecting: "Reconnecting"
    case .buffering: "Buffering"
    default: "Loading"
    }
  }
}

private struct AddressSheet: View {
  let open: (URL) -> Void
  @Environment(\.dismiss) private var dismiss
  @State private var address = ""

  var body: some View {
    let url = MediaSource.stream(address)
    VStack(alignment: .leading, spacing: 16) {
      Text("Open URL").font(.headline)
      TextField("https://", text: $address)
        .textFieldStyle(.roundedBorder)
        .accessibilityLabel("Media URL")
        .autocorrectionDisabled()
      HStack {
        Text("Use HTTP or HTTPS without a username or password.")
          .font(.caption).foregroundStyle(.secondary)
        Spacer()
        Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("Open") {
          guard let url else { return }
          dismiss()
          open(url)
        }.keyboardShortcut(.defaultAction).disabled(url == nil)
      }
    }
    .padding(22).frame(width: 500)
    .onDisappear { address = "" }
  }
}
