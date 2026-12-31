import SwiftUI
import XVP

struct AudioPanel: View {
  let session: Session

  var body: some View {
    let player = session.player
    PanelForm {
      if player.audioTracks.isEmpty {
        Label(String(localized: .macNoAudioTrack), systemImage: "waveform.slash")
          .foregroundStyle(.secondary)
      } else {
        PanelSection(title: String(localized: .macCaptionTracks)) {
          ForEach(player.audioTracks) { track in
            ChoiceRow(
              title: track.title(in: player.audioTracks), detail: detail(track),
              isChosen: track.id == player.selectedAudioTrack?.id
            ) { player.selectedAudioTrack = track }
          }
        }
      }
      Divider()
      OutputPicker(player: player)
      PanelSlider(
        title: String(localized: .macAudioTiming),
        value: Binding(
          get: { (player.audioDelay * 1000).rounded() },
          set: { player.audioDelay = $0 / 1000 }),
        range: session.isFile && player.canChangeSound ? -5000...5000 : -200...200,
        fineAdjustment: (10, String(localized: .macAudioTimingHelp))
      ) {
        $0.formatted(.number.grouping(.never).sign(strategy: .always(includingZero: false)))
          + String(localized: .macMillisecondsUnit)
      }
      .disabled(!player.canDelayAudio || player.audioTracks.isEmpty)
      Divider()
      PanelSection(title: String(localized: .macEqualizer)) {
        EqualizerView(player: player, preferences: session.preferences)
      }
      .disabled(!player.canChangeSound)
      if !player.canChangeSound {
        Text(String(localized: .macTheEqualizerDoesNotWorkForThis)).foregroundStyle(.secondary)
      }
    }
  }

  private func detail(_ track: MediaTrack) -> String {
    [track.codecName, ChannelName.of(track.channels) ?? ""]
      .filter { !$0.isEmpty }.joined(separator: ", ")
  }
}

/// Where the sound goes. Only this window goes there.
private struct OutputPicker: View {
  let player: Player
  private enum Retry {
    case list
    case select(XVPMacAudioOutput?)
  }
  @State private var retry = Retry.list
  @State private var issue: String?
  @State private var isSwitching = false
  @State private var outputs: [XVPMacAudioOutput] = []

  var body: some View {
    HStack(spacing: 8) {
      Text(.macOutput).fixedSize().accessibilityHidden(true)
      AudioOutputControl(
        current: player.audioOutput, outputs: outputs, isSwitching: isSwitching, choose: choose
      )
    }
    .task { await loadDevices() }
    if let issue {
      Text(issue).foregroundStyle(.secondary)
      Button(String(localized: .macTryAgain)) {
        switch retry {
        case .list: Task { await loadDevices() }
        case .select(let output): choose(output)
        }
      }.disabled(isSwitching)
    }
  }

  private func loadDevices() async {
    do {
      outputs = try await XVPMacAudioOutput.choices()
      issue = nil
    } catch {
      retry = .list
      issue = String(localized: .macCouldNotReadTheAudioDevices)
    }
  }

  private func choose(_ output: XVPMacAudioOutput?) {
    guard !isSwitching else { return }
    isSwitching = true
    Task {
      defer { isSwitching = false }
      do {
        try await player.selectAudioOutput(output)
        await loadDevices()
      } catch {
        retry = .select(output)
        issue = String(localized: .macCouldNotChangeTheAudioOutput)
        if let issue { AccessibilityNotification.Announcement(issue).post() }
      }
    }
  }
}

struct AudioOutputControl: View {
  let current: XVPMacAudioOutput?
  let outputs: [XVPMacAudioOutput]
  let isSwitching: Bool
  let choose: (XVPMacAudioOutput?) -> Void

  var selection: Binding<String?> {
    Binding {
      current?.id
    } set: { id in
      guard !isSwitching, id != current?.id else { return }
      if let id {
        if let output = outputs.first(where: { $0.id == id }) { choose(output) }
      } else {
        choose(nil)
      }
    }
  }

  var body: some View {
    Picker(String(localized: .macOutput), selection: selection) {
      Text(.macSameAsTheMac).tag(String?.none)
      if let current, !outputs.contains(where: { $0.id == current.id }) {
        Text(current.name).tag(Optional(current.id))
      }
      ForEach(outputs) { output in
        Text(output.name).tag(Optional(output.id))
      }
    }
    .labelsHidden()
    .disabled(isSwitching)
    .help(
      current?.name ?? outputs.first(where: \.isSystemDefault)?.name
        ?? String(localized: .macSameAsTheMac)
    )
    .frame(maxWidth: .infinity, alignment: .trailing)
    .padding(.leading, 24)
    .overlay(alignment: .leading) {
      if isSwitching {
        ProgressView().controlSize(.small).accessibilityLabel(String(localized: .macChangingOutput))
      }
    }
    .frame(minHeight: 24)
  }
}

private struct EqualizerView: View {
  let player: Player
  let preferences: Preferences
  @State private var draft = ""
  @State private var editing = false
  @State private var replacing: String?
  @State private var deleting = false
  @State private var chosen: String?

  private static let presets: [(name: String, value: XVPEqualizer?)] = [
    (String(localized: .macOff), nil), (String(localized: .macClearVoices), .dialogue),
    (String(localized: .macMoreBass), .bass),
  ]

  var body: some View {
    let gains = (player.equalizer ?? .flat).gains
    let names = preferences.equalizers.keys.sorted {
      $0.localizedStandardCompare($1) == .orderedAscending
    }
    let saved =
      chosen.flatMap { preferences.equalizers[$0] == gains ? $0 : nil }
      ?? names.first { preferences.equalizers[$0] == gains && player.equalizer != nil }
    let preset =
      saved ?? Self.presets.first { $0.value == player.equalizer }?.name
      ?? String(localized: .macCustom)
    PanelRow(title: String(localized: .macPreset)) {
      Picker(
        String(localized: .macPreset),
        selection: Binding {
          preset
        } set: { name in
          chosen = name
          player.equalizer =
            preferences.equalizers[name].flatMap { XVPEqualizer(gains: $0) }
            ?? Self.presets.first { $0.name == name }?.value
        }
      ) {
        ForEach(Self.presets, id: \.name) { Text($0.name).tag($0.name) }
        if !names.isEmpty {
          Divider()
          ForEach(names, id: \.self) { name in Text(name).tag(name) }
        }
        if preset == String(localized: .macCustom) {
          Text(String(localized: .macCustom)).tag(String(localized: .macCustom))
        }
      }
      .frame(maxWidth: 140)
      Menu {
        Button(String(localized: .macSavePreset), systemImage: "plus") {
          replacing = nil
          draft = ""
          editing = true
        }
        if let saved {
          Button(String(localized: .macRenamePreset), systemImage: "pencil") {
            replacing = saved
            draft = saved
            editing = true
          }
          Button(String(localized: .macDeletePreset), systemImage: "trash", role: .destructive) {
            replacing = saved
            deleting = true
          }
        }
      } label: {
        Label(String(localized: .macMore), systemImage: "ellipsis.circle")
      }.labelStyle(.iconOnly).menuIndicator(.hidden).fixedSize()
    }
    .alert(String(localized: .macPreset), isPresented: $editing) {
      TextField(String(localized: .macPreset), text: $draft)
      Button(String(localized: .macCancel), role: .cancel) {}
      Button(String(localized: .macSave)) {
        preferences.saveEqualizer(draft, gains: gains, replacing: replacing)
        chosen = draft.trimmingCharacters(in: .whitespacesAndNewlines)
      }
      .disabled(!preferences.validPreset(draft, replacing: replacing))
    }
    .confirmationDialog(String(localized: .macDeletePreset), isPresented: $deleting) {
      Button(String(localized: .macDeletePreset), role: .destructive) {
        if let replacing { preferences.equalizers[replacing] = nil }
        chosen = nil
      }
    }
    HStack(spacing: 0) {
      ForEach(Array(zip(XVPEqualizer.frequencies, gains).enumerated()), id: \.element.0) {
        index, band in
        EqualizerBand(frequency: band.0, gain: band.1) { set($0, at: index) }
      }
    }
    .frame(height: 132)
  }

  private func set(_ gain: Int8, at index: Int) {
    var gains = (player.equalizer ?? .flat).gains
    gains[index] = gain
    player.equalizer = gains.allSatisfy { $0 == 0 } ? nil : XVPEqualizer(gains: gains)
  }
}

/// One band, from 12 dB down at the bottom to 12 dB up at the top.
private struct EqualizerBand: View {
  let frequency: Double
  let gain: Int8
  let change: (Int8) -> Void
  @State private var detents: Detents?

  var body: some View {
    VStack(spacing: 4) {
      GeometryReader { area in
        let middle = area.size.height / 2
        let y = middle - CGFloat(gain) / 12 * (middle - 6)
        ZStack(alignment: .top) {
          Capsule().fill(.tertiary).frame(width: 3)
          Capsule().fill(.tint).frame(width: 3, height: abs(y - middle)).offset(y: min(y, middle))
          Circle().fill(.white).frame(width: 12, height: 12).offset(y: y - 6)
        }
        .frame(maxWidth: .infinity)
        .contentShape(.rect)
        .gesture(
          DragGesture(minimumDistance: 0)
            .onChanged { value in
              let wanted = (middle - value.location.y) / (middle - 6) * 12
              var detents = detents ?? Detents(scale: (middle - 6) / 12)
              let rest = detents.move(
                to: wanted, at: value.time.timeIntervalSinceReferenceDate, stops: [0],
                isFree: NSEvent.isFree)
              self.detents = detents
              let next = Int8(min(max(rest.value.rounded(), -12), 12))
              if next != gain { change(next) }
              if rest.arrives { Haptics.align() }
            }
            .onEnded { _ in detents = nil }
        )
      }
      Text(label).font(.caption).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.8)
    }
    .frame(maxWidth: .infinity)
    .help(spoken)
    // A click does not take the arrow keys away from the film.
    .focusable(interactions: .activate)
    .onMoveCommand { direction in
      if direction == .up { change(min(gain + 1, 12)) }
      if direction == .down { change(max(gain - 1, -12)) }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(String(localized: .macEqualizerBand(spoken)))
    .accessibilityValue(String(localized: .macEqualizerGain(gain.formatted())))
    .accessibilityAdjustableAction { direction in
      switch direction {
      case .increment: change(min(gain + 1, 12))
      case .decrement: change(max(gain - 1, -12))
      @unknown default: break
      }
    }
  }

  private var label: String {
    frequency < 1000
      ? Int(frequency).formatted() : String(localized: .macShortFrequency(Int(frequency / 1000)))
  }

  private var spoken: String {
    frequency < 1000
      ? String(localized: .macHertz(Int(frequency)))
      : String(localized: .macKilohertz(Int(frequency / 1000)))
  }
}
