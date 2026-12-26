import SwiftUI
import XVP

struct AudioPanel: View {
  let session: Session

  var body: some View {
    @Bindable var player = session.player
    PanelForm {
      PanelSection(title: "Sound") {
        if player.audioTracks.isEmpty {
          Text("There is no sound.").foregroundStyle(.secondary)
        }
        ForEach(player.audioTracks) { track in
          ChoiceRow(
            title: track.name, detail: detail(track),
            isChosen: track.id == player.selectedAudioTrack?.id
          ) { player.selectedAudioTrack = track }
        }
      }
      PanelSection(title: "Output") { OutputPicker(player: player) }
      PanelSection(title: "Delay") {
        PanelSlider(
          title: "Play the sound later", value: $player.audioDelay, range: -0.2...0.2
        ) { ($0 * 1000).formatted(.number.precision(.fractionLength(0))) + " ms" }
      }
      .disabled(!player.canDelayAudio)
      PanelSection(title: "Equalizer") { EqualizerView(player: player) }
        .disabled(!player.canChangeSound)
      if !player.canChangeSound {
        Text("The equalizer does not work for this source.").foregroundStyle(.secondary)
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
  @State private var outputs: [XVPMacAudioOutput] = []

  var body: some View {
    VStack(alignment: .leading, spacing: 0) {
      ChoiceRow(
        title: "Same as the Mac", detail: outputs.first(where: \.isSystemDefault)?.name,
        isChosen: player.audioOutput == nil
      ) { choose(nil) }
      ForEach(outputs) { output in
        ChoiceRow(title: output.name, isChosen: player.audioOutput?.id == output.id) {
          choose(output)
        }
      }
    }
    .task { outputs = (try? await XVPMacAudioOutput.choices()) ?? [] }
  }

  private func choose(_ output: XVPMacAudioOutput?) {
    Task {
      try? await player.selectAudioOutput(output)
      outputs = (try? await XVPMacAudioOutput.choices()) ?? outputs
    }
  }
}

private struct EqualizerView: View {
  let player: Player

  private static let presets: [(name: String, value: XVPEqualizer?)] = [
    ("Off", nil), ("Clear voices", .dialogue), ("More bass", .bass),
  ]

  var body: some View {
    let gains = (player.equalizer ?? .flat).gains
    let preset = Self.presets.first { $0.value == player.equalizer }?.name ?? "Custom"
    PanelRow(title: "Preset") {
      Picker(
        "Preset",
        selection: Binding {
          preset
        } set: { name in
          player.equalizer = Self.presets.first { $0.name == name }?.value
        }
      ) {
        ForEach(Self.presets, id: \.name) { Text($0.name).tag($0.name) }
        if preset == "Custom" { Text("Custom").tag("Custom") }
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
      Text(label).font(.caption).foregroundStyle(.secondary).fixedSize()
    }
    .frame(maxWidth: .infinity)
    // A click does not take the arrow keys away from the film.
    .focusable(interactions: .activate)
    .onMoveCommand { direction in
      if direction == .up { change(min(gain + 1, 12)) }
      if direction == .down { change(max(gain - 1, -12)) }
    }
    .accessibilityElement(children: .ignore)
    .accessibilityLabel("\(spoken) band")
    .accessibilityValue("\(gain) decibels")
    .accessibilityAdjustableAction { direction in
      switch direction {
      case .increment: change(min(gain + 1, 12))
      case .decrement: change(max(gain - 1, -12))
      @unknown default: break
      }
    }
  }

  private var label: String {
    frequency < 1000 ? "\(Int(frequency))" : "\(Int(frequency / 1000))k"
  }

  private var spoken: String {
    frequency < 1000 ? "\(Int(frequency)) hertz" : "\(Int(frequency / 1000)) kilohertz"
  }
}
