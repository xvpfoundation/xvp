import AVKit
import SwiftUI
import UniformTypeIdentifiers
import XVP

@main
struct XVPExampleApp: App {
  var body: some Scene {
    WindowGroup {
      PlayerScreen()
        .preferredColorScheme(.dark)
    }
  }
}

private struct Selection: Identifiable {
  let id = UUID()
  let url: URL
  let title: String
  let autoplay: Bool
  var options = XVPOptions()

  init(_ url: URL, title: String? = nil, autoplay: Bool = true) {
    self.url = url
    self.title = title ?? url.host ?? url.deletingPathExtension().lastPathComponent
    self.autoplay = autoplay
  }
}

private struct PlayerScreen: View {
  @State private var player = XVPPlayer(handleAudioInterruptions: true)
  @State private var selection: Selection?
  @State private var scopedFile: URL?
  @State private var importing = false
  @State private var pickingSubtitles = false
  @State private var subtitleFile: String?
  @State private var captionTask: Task<Void, Never>?
  @State private var browsing = false
  @State private var enteringURL = false
  @State private var expanded = false
  @State private var inspecting = false
  @State private var stepping = false
  @State private var address = ""
  @State private var problem: String?
  @State private var loopStart: TimeInterval?

  private let accent = Color(red: 103 / 255, green: 249 / 255, blue: 209 / 255)

  var body: some View {
    ZStack {
      if expanded {
        video.frame(maxWidth: .infinity, maxHeight: .infinity)
          .background(Color.black.ignoresSafeArea())
      } else {
        library
      }
    }
    .statusBarHidden(expanded)
    .tint(accent)
    .onAppear {
      if selection == nil { sample(autoplay: false) }
    }
    .task(id: selection?.id) {
      guard let selection else { return }
      await load(selection)
    }
    .onDisappear {
      captionTask?.cancel()
      Task { await releaseFile() }
    }
    .fileImporter(isPresented: $importing, allowedContentTypes: [.data]) { result in
      do {
        let url = try result.get()
        if pickingSubtitles { changeCaptions(url) } else { selection = Selection(url) }
      } catch {
        problem = "Could not open the selected file."
      }
    }
    #if targetEnvironment(simulator)
      .sheet(isPresented: $browsing) {
        CodecBrowser { selection = $0 }
        .preferredColorScheme(.dark)
        .tint(accent)
      }
    #endif
    .sheet(isPresented: $inspecting) {
      PlaybackInspector(player: player)
        .preferredColorScheme(.dark)
        .tint(accent)
    }
    .alert("Open URL", isPresented: $enteringURL) {
      TextField("https://", text: $address)
        .keyboardType(.URL)
        .textInputAutocapitalization(.never)
        .autocorrectionDisabled()
      Button("Cancel", role: .cancel) { address = "" }
      Button("Open") {
        defer { address = "" }
        guard let url = URL(string: address.trimmingCharacters(in: .whitespacesAndNewlines)),
          ["https", "http"].contains(url.scheme?.lowercased() ?? ""), url.host?.isEmpty == false,
          url.user == nil, url.password == nil
        else {
          problem = "Enter an HTTP or HTTPS media URL without embedded credentials."
          return
        }
        selection = Selection(url)
      }
    }
  }

  private var video: some View {
    XVPPlayerView(player)
      .background(.black)
      .overlay {
        if [.loading, .buffering, .reconnecting].contains(player.state) {
          ProgressView().allowsHitTesting(false)
        }
      }
      .overlay(alignment: .topTrailing) {
        if expanded || player.usesSoftwareDecoding {
          Button {
            expanded.toggle()
          } label: {
            Image(
              systemName: expanded
                ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right"
            )
            .frame(width: 44, height: 44)
            .background(.black.opacity(0.55), in: .circle)
          }
          .tint(.white)
          .accessibilityLabel(expanded ? "Exit full screen" : "Full screen")
          .padding(8)
        }
      }
  }

  private var library: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 24) {
        HStack {
          Image("FlowLogo")
            .resizable().scaledToFit().frame(height: 32)
            .accessibilityLabel("XVP")
          Spacer()
          if let media = player.media {
            playbackMenu(media)
          }
        }
        .padding(.horizontal, 4)
        video
          .aspectRatio(16 / 9, contentMode: .fit)
          .clipShape(.rect(cornerRadius: 18))
        nowPlaying
        if let message = problem ?? player.error?.localizedDescription {
          Text(message).foregroundStyle(accent)
        }
        sources
      }
      .frame(maxWidth: 780)
      .padding(20)
      .frame(maxWidth: .infinity)
    }
    .background(
      LinearGradient(
        colors: [Color(red: 16 / 255, green: 46 / 255, blue: 42 / 255), .black],
        startPoint: .topLeading, endPoint: .center
      )
      .ignoresSafeArea()
    )
  }

  @ViewBuilder private func playbackMenu(_ media: XVPMedia) -> some View {
    Menu {
      if let dash = media.dash {
        DASHControls(dash: dash, player: player, problem: $problem)
      } else {
        ForEach([XVPTrack.Kind.audio, .subtitle], id: \.rawValue) { kind in
          let tracks = media.tracks.filter { $0.kind == kind }
          if !tracks.isEmpty {
            Section(kind == .audio ? "Audio" : "Subtitles") {
              if kind == .subtitle {
                Button("Off") { select(kind, nil) }
              }
              ForEach(tracks) { track in
                let description = [track.title, track.language, track.codec.uppercased()].filter {
                  !$0.isEmpty
                }.joined(separator: " · ")
                Button {
                  select(kind, track.id)
                } label: {
                  Label(
                    description.isEmpty ? "Track \(track.id)" : description,
                    systemImage: track.selected ? "checkmark" : "circle")
                }
              }
            }
          }
        }
      }
      if player.usesSoftwareDecoding, media.tracks.contains(where: { $0.kind == .audio }) {
        Menu("Equalizer", systemImage: "slider.vertical.3") {
          Button("Flat") { player.setEqualizer(nil) }
          Button("Dialogue") { player.setEqualizer(.dialogue) }
          Button("Bass") { player.setEqualizer(.bass) }
        }
        Menu("Audio sync", systemImage: "waveform") {
          let delay = Int((player.options.audioDelay * 1000).rounded())
          Section("Audio delay \(delay) ms") {
            Button("Earlier by 25 ms") { adjustAudio(delay - 25) }.disabled(delay <= -200)
            Button("Later by 25 ms") { adjustAudio(delay + 25) }.disabled(delay >= 200)
            Button("Reset") { adjustAudio(0) }.disabled(delay == 0)
          }
        }
      }
      Menu("Subtitle file", systemImage: "captions.bubble") {
        Button("Choose file…") {
          pickingSubtitles = true
          importing = true
        }
        if let subtitleFile { Button("Remove " + subtitleFile) { changeCaptions(nil) } }
        Section("Delay " + player.subtitleDelay.formatted() + " s") {
          Button("Earlier by 0.25 s") { player.subtitleDelay -= 0.25 }
          Button("Later by 0.25 s") { player.subtitleDelay += 0.25 }
          Button("Reset delay") { player.subtitleDelay = 0 }
        }
      }
      if !media.chapters.isEmpty {
        Menu("Chapters") {
          ForEach(Array(media.chapters.enumerated()), id: \.offset) { index, chapter in
            Button(chapter.title.isEmpty ? "Chapter \(index+1)" : chapter.title) {
              Task { try? await player.seek(toChapter: index) }
            }
          }
        }
      }
      if player.seekableRange != nil, !player.isLive {
        if player.canStepForward {
          Button("Next frame", systemImage: "forward.frame", action: step)
            .disabled(stepping)
        }
        Menu("Repeat section", systemImage: "repeat") {
          if let range = player.loopRange {
            Button("Stop repeating \(clock(range.lowerBound)) – \(clock(range.upperBound))") {
              player.clearLoop()
            }
          } else if let start = loopStart {
            Button("End here and repeat from \(clock(start))") {
              let end = player.currentTime
              guard end > start else { return }
              let id = selection?.id
              Task {
                guard id == selection?.id else { return }
                do {
                  try await player.repeatSection(start..<end)
                  loopStart = nil
                } catch is CancellationError { return } catch {
                  problem = "Couldn't repeat this section. Choose a longer range."
                }
              }
            }
            .disabled(player.currentTime - start < 0.1)
            Button("Clear start") { loopStart = nil }
          } else {
            Button("Start here") { loopStart = player.currentTime }
          }
        }
      }
      Picker("Video size", selection: $player.videoSizing) {
        Text("Fit").tag(XVPVideoSizing.fit)
        Text("Fill").tag(XVPVideoSizing.fill)
        Text("Stretch").tag(XVPVideoSizing.stretch)
        Text("4∶3").tag(XVPVideoSizing.fourByThree)
        Text("16∶9").tag(XVPVideoSizing.sixteenByNine)
      }
      .pickerStyle(.menu)
      Button("Playback details", systemImage: "chart.bar") { inspecting = true }
      Menu("Speed") {
        ForEach([0.5, 0.75, 1, 1.25, 1.5, 2], id: \.self) { rate in
          Button("\(rate.formatted())×") { player.setRate(Float(rate)) }
        }
      }
    } label: {
      Image(systemName: "slider.horizontal.3").frame(width: 44, height: 44)
    }
    .accessibilityLabel("Playback options")
  }

  private func adjustAudio(_ milliseconds: Int) {
    Task {
      do { try await player.setAudioDelay(Double(milliseconds) / 1000) } catch is CancellationError
      { return } catch { problem = error.localizedDescription }
    }
  }

  private func changeCaptions(_ url: URL?) {
    captionTask?.cancel()
    problem = nil
    let id = selection?.id
    captionTask = Task {
      do {
        var data: Data?
        if let url { data = try await readCaptions(url) }
        try Task.checkCancellation()
        guard id == selection?.id else { return }
        try await player.setSubtitles(data)
        subtitleFile = url?.lastPathComponent
      } catch is CancellationError { return } catch {
        problem = "Could not load subtitles. Choose a UTF-8 ASS, SRT or WebVTT file up to 2 MiB."
      }
    }
  }

  @concurrent private func readCaptions(_ url: URL) async throws -> Data {
    let scoped = url.startAccessingSecurityScopedResource()
    defer { if scoped { url.stopAccessingSecurityScopedResource() } }
    let file = try FileHandle(forReadingFrom: url)
    defer { try? file.close() }
    guard let data = try file.read(upToCount: 2 * 1024 * 1024 + 1) else {
      throw XVPError.invalidSource
    }
    return data
  }

  private func select(_ kind: XVPTrack.Kind, _ id: Int32?) {
    problem = nil
    Task {
      do {
        try await player.select(kind, id: id)
        if kind == .subtitle && player.usesSoftwareDecoding { subtitleFile = nil }
      } catch is CancellationError { return } catch {
        problem = error.localizedDescription
      }
    }
  }

  private func step() {
    guard !stepping else { return }
    stepping = true
    let id = selection?.id
    Task {
      defer { stepping = false }
      guard id == selection?.id else { return }
      do {
        try await player.stepForward()
      } catch is CancellationError {
        return
      } catch {
        if id == selection?.id { problem = error.localizedDescription }
      }
    }
  }

  private var nowPlaying: some View {
    HStack {
      VStack(alignment: .leading, spacing: 5) {
        Text(selection?.title ?? "Choose media")
          .font(.title2.bold()).lineLimit(1)
        HStack {
          Text(status)
          if player.isLive {
            Text("LIVE").foregroundStyle(accent)
          } else if let duration = player.duration {
            Text("\(clock(player.currentTime)) / \(clock(duration))").monospacedDigit()
          }
        }
        .font(.subheadline).foregroundStyle(.secondary)
      }
      Spacer()
      if player.state == .paused, player.canStepForward {
        Button(action: step) {
          Image(systemName: "forward.frame").frame(width: 44, height: 44)
            .background(.white.opacity(0.09), in: .circle)
        }
        .accessibilityLabel("Next frame")
        .disabled(stepping)
      }
      Button {
        player.isMuted.toggle()
      } label: {
        Image(systemName: player.isMuted ? "speaker.slash.fill" : "speaker.wave.2.fill")
          .frame(width: 44, height: 44)
          .background(.white.opacity(0.09), in: .circle)
      }
      .accessibilityLabel(player.isMuted ? "Unmute" : "Mute")
      Button {
        if player.wantsPlayback { player.pause() } else { player.play() }
      } label: {
        Image(systemName: player.wantsPlayback ? "pause.fill" : "play.fill")
          .font(.title3)
          .frame(width: 54, height: 54)
          .foregroundStyle(.black).background(accent, in: .circle)
      }
      .accessibilityLabel(player.wantsPlayback ? "Pause media" : "Play media")
      .disabled([.idle, .loading, .failed].contains(player.state))
    }
    .padding(.horizontal, 4)
  }

  private var sources: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("Sources").font(.headline).padding(.leading, 4)
      VStack(spacing: 0) {
        row("Open file", icon: "folder") {
          pickingSubtitles = false
          importing = true
        }
        Divider()
        row("Open URL", icon: "link") { enteringURL = true }
        Divider()
        row("Night Signal", icon: "moon.stars", detail: "Sample") { sample() }
        Divider()
        row("Night Signal", icon: "waveform", detail: "Audio sync & EQ") {
          sample(audioControls: true)
        }
        #if targetEnvironment(simulator)
          Divider()
          row("Codec browser", icon: "film.stack", detail: "Local harness") { browsing = true }
          Divider()
          row("Adaptive DASH", icon: "chart.line.uptrend.xyaxis", detail: "144p / 270p") {
            if let url = URL(string: "http://127.0.0.1:5185/media/slow.mpd") {
              selection = Selection(url, title: "Adaptive DASH")
            }
          }
          Divider()
          row("Live DASH", icon: "clock.arrow.circlepath", detail: "DVR") {
            if let url = URL(string: "http://127.0.0.1:5185/media/dvr.mpd") {
              selection = Selection(url, title: "Live DASH")
            }
          }
          Divider()
          row("Live MPEG-TS", icon: "dot.radiowaves.left.and.right", detail: "Stream") {
            if let url = URL(string: "http://127.0.0.1:5185/channel.ts") {
              selection = Selection(url, title: "Live MPEG-TS")
            }
          }
          Divider()
          row("Live HLS", icon: "dot.radiowaves.left.and.right", detail: "Stream") {
            if let url = URL(string: "http://127.0.0.1:5185/live.m3u8") {
              selection = Selection(url, title: "Live HLS")
            }
          }
        #endif
      }
      .padding(.horizontal, 18)
      .background(.white.opacity(0.075), in: .rect(cornerRadius: 20))
    }
    .padding(.top, 12)
  }

  private func row(
    _ title: String, icon: String, detail: String? = nil,
    action: @escaping () -> Void
  ) -> some View {
    Button(action: action) {
      HStack(spacing: 12) {
        Image(systemName: icon).frame(width: 26)
        Text(title).foregroundStyle(.white)
        Spacer()
        if let detail { Text(detail).font(.footnote).foregroundStyle(.secondary) }
        Image(systemName: "chevron.right").font(.caption.bold()).foregroundStyle(.tertiary)
      }
      .frame(minHeight: 56).contentShape(.rect)
    }
  }

  private var status: String {
    switch player.state {
    case .idle: "Idle"
    case .loading: "Loading"
    case .paused: "Paused"
    case .playing: "Playing"
    case .buffering: "Buffering"
    case .reconnecting: "Reconnecting"
    case .ended: "Ended"
    case .failed: "Unavailable"
    }
  }

  private func clock(_ time: TimeInterval) -> String {
    Duration.seconds(time).formatted(.time(pattern: .minuteSecond))
  }

  private func sample(autoplay: Bool = true, audioControls: Bool = false) {
    guard let url = Bundle.main.url(forResource: "night-signal", withExtension: "mp4") else {
      problem = "The sample is missing from the app bundle."
      return
    }
    var item = Selection(url, title: "Night Signal", autoplay: autoplay)
    if audioControls { item.options.equalizer = .flat }
    selection = item
  }

  private func load(_ item: Selection) async {
    guard !Task.isCancelled else { return }
    loopStart = nil
    captionTask?.cancel()
    subtitleFile = nil
    await releaseFile()
    guard !Task.isCancelled, selection?.id == item.id else { return }
    problem = nil
    if item.url.isFileURL && item.url.startAccessingSecurityScopedResource() {
      scopedFile = item.url
    }
    do {
      try AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
      if !item.url.isFileURL && item.url.pathExtension.lowercased() == "ts" && item.autoplay {
        try AVAudioSession.sharedInstance().setActive(true)
      }
      try await player.open(item.url, autoplay: item.autoplay, options: item.options)
    } catch is CancellationError {
      return
    } catch {
      problem = error.localizedDescription
    }
  }

  private func releaseFile() async {
    // A previous HTTP read can take seconds to finish. Only a scoped
    // file requires waiting for worker teardown before opening the next item.
    guard let file = scopedFile else {
      player.close()
      return
    }
    scopedFile = nil
    // A cancelled SwiftUI load must still finish the security-scoped access.
    await Task { try? await player.shutdown() }.value
    file.stopAccessingSecurityScopedResource()
  }
}

#if targetEnvironment(simulator)
  private struct CodecBrowser: View {
    struct Item: Decodable, Identifiable {
      let id, path, video, audio, container: String
      var summary: String {
        [container.uppercased(), video, audio].filter { $0 != "none" && $0 != "—" }.joined(
          separator: " · ")
      }
    }
    private struct Catalog: Decodable { let cases: [Item] }
    @Environment(\.dismiss) private var dismiss
    @State private var items: [Item]?
    @State private var query = ""
    @State private var failed = false
    let select: (Selection) -> Void
    private let base = "http://127.0.0.1:5185"

    var body: some View {
      NavigationStack {
        Group {
          if let items {
            List(
              items.filter {
                query.isEmpty || ($0.id + " " + $0.summary).localizedCaseInsensitiveContains(query)
              }
            ) { item in
              Button {
                guard item.path.hasPrefix("/"), let url = URL(string: base + item.path) else {
                  return
                }
                select(Selection(url, title: item.id))
                dismiss()
              } label: {
                VStack(alignment: .leading, spacing: 4) {
                  Text(item.id).foregroundStyle(.primary)
                  Text(item.summary).font(.caption).foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(.rect)
              }
            }
            .searchable(text: $query, prompt: "Search by codec or container")
          } else if failed {
            ContentUnavailableView(
              "Harness offline", systemImage: "wifi.slash",
              description: Text("Start the local XVP harness on port 5185."))
          } else {
            ProgressView()
          }
        }
        .navigationTitle("Codec browser")
        .toolbar { Button("Done") { dismiss() } }
        .task {
          guard let url = URL(string: base + "/api/cases") else { return }
          do {
            let (data, _) = try await URLSession.shared.data(from: url)
            items = try JSONDecoder().decode(Catalog.self, from: data).cases
          } catch { failed = true }
        }
      }
    }
  }
#endif

private struct DASHControls: View {
  let dash: XVPDASH
  let player: XVPPlayer
  @Binding var problem: String?

  var body: some View {
    Menu("Quality", systemImage: "display") {
      Button {
        select(0, dash.audioLanguage)
      } label: {
        Label("Automatic", systemImage: player.options.videoBitrate == 0 ? "checkmark" : "circle")
      }
      ForEach(Array(dash.levels.enumerated()), id: \.offset) { _, level in
        Button {
          select(level.bitrate, dash.audioLanguage)
        } label: {
          Label(
            "\(level.label) · \(level.bitrate/1000) kbps",
            systemImage: player.options.videoBitrate == level.bitrate ? "checkmark" : "circle")
        }
      }
    }
    if !dash.audioLanguages.isEmpty {
      Menu("Audio", systemImage: "speaker.wave.2") {
        ForEach(dash.audioLanguages, id: \.self) { language in
          Button {
            select(player.options.videoBitrate, language)
          } label: {
            Label(
              Locale.current.localizedString(forLanguageCode: language) ?? language,
              systemImage: language == dash.audioLanguage ? "checkmark" : "circle")
          }
        }
      }
    }
  }
  private func select(_ rate: UInt64, _ language: String) {
    problem = nil
    Task {
      do {
        try await player.selectDASH(videoBitrate: rate, audioLanguage: language)
      } catch is CancellationError { return } catch { problem = error.localizedDescription }
    }
  }
}

private struct PlaybackInspector: View {
  let player: XVPPlayer
  @Environment(\.dismiss) private var dismiss
  @State private var report: XVPStatistics?
  @State private var snapshot: CGImage?

  var body: some View {
    NavigationStack {
      List {
        Section("Output") {
          LabeledContent(
            "Renderer", value: player.usesSoftwareDecoding ? "Sample buffers" : "AVPlayer")
          LabeledContent("Clock speed", value: "\(player.playbackRate.formatted())×")
          LabeledContent("Reconnects", value: player.reconnectAttempts.formatted())
          LabeledContent(
            "Dropped frames", value: report?.droppedFrames?.formatted() ?? "Unavailable")
          if let count = report?.videoFrames {
            LabeledContent("Total frames", value: count.formatted())
          }
          if let count = report?.corruptedFrames {
            LabeledContent("Corrupted frames", value: count.formatted())
          }
          if let count = report?.stalls {
            LabeledContent("Stalls", value: count.formatted())
          }
          if let count = report?.bytesTransferred {
            LabeledContent("Transferred", value: count.formatted(.byteCount(style: .file)))
          }
        }
        Section("Paused frame") {
          if let snapshot {
            Image(decorative: snapshot, scale: 1).resizable().scaledToFit()
          } else {
            Text(player.state == .paused ? "Frame unavailable" : "Pause to preview a frame.")
              .foregroundStyle(.secondary)
          }
        }
      }
      .navigationTitle("Playback details")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar { Button("Done") { dismiss() } }
      .task(id: player.state) {
        snapshot = nil
        if player.state == .paused { snapshot = await player.snapshot() }
      }
      .task {
        while !Task.isCancelled {
          report = await player.statistics()
          do { try await Task.sleep(for: .seconds(1)) } catch { break }
        }
      }
    }
  }
}
