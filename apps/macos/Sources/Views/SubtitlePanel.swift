import SwiftUI
import XVP

struct SubtitlePanel: View {
  let session: Session

  var body: some View {
    @Bindable var player = session.player
    PanelForm {
      PanelSection(title: "Subtitles") {
        ChoiceRow(title: "Off", isChosen: player.selectedSubtitleTrack == nil) {
          session.choose(subtitles: nil, quietly: true)
        }
        ForEach(player.subtitleTracks) { track in
          ChoiceRow(title: track.name, isChosen: track.id == player.selectedSubtitleTrack?.id) {
            session.choose(subtitles: track, quietly: true)
          }
        }
        Button("Add File…") { Task { await session.pickSubtitles() } }.padding(.top, 2)
      }
      PanelSection(title: "Delay") {
        PanelSlider(
          title: "Show them later", value: $player.subtitleDelay, range: -10...10
        ) { Session.name(ofDelay: $0) }
      }
      PanelSection(title: "Look") {
        SubtitleLookPanel(look: Bindable(session.preferences).subtitles)
      }
    }
  }
}

/// It is the same look for every film, so a change here is also in the settings.
private struct SubtitleLookPanel: View {
  @Binding var look: SubtitleLook

  var body: some View {
    PanelRow(title: "Use the caption style of the Mac") {
      Toggle("Use the caption style of the Mac", isOn: $look.followsSystem).toggleStyle(.switch)
    }
    PanelSlider(title: "Size", value: $look.size, range: SubtitleLook.sizes, neutral: 1) {
      $0.formatted(.percent.precision(.fractionLength(0)))
    }
    PanelSlider(
      title: "Height", value: $look.height, range: SubtitleLook.heights,
      neutral: SubtitleLook().height
    ) { $0.formatted(.percent.precision(.fractionLength(0))) }
    Group {
      PanelRow(title: "Color") { SubtitleTintPicker(tint: $look.tint) }
      PanelRow(title: "Edge") { SubtitleEdgePicker(edge: $look.edge) }
    }
    .disabled(look.followsSystem)
  }
}

private struct SubtitleTintPicker: View {
  @Binding var tint: SubtitleLook.Tint

  var body: some View {
    Picker("Color", selection: $tint) {
      ForEach(SubtitleLook.Tint.allCases, id: \.self) { Text($0.rawValue.capitalized).tag($0) }
    }
  }
}

private struct SubtitleEdgePicker: View {
  @Binding var edge: SubtitleLook.Edge

  var body: some View {
    Picker("Edge", selection: $edge) {
      ForEach(SubtitleLook.Edge.allCases, id: \.self) { Text($0.rawValue.capitalized).tag($0) }
    }
  }
}

/// The same for the settings.
struct SubtitleLookEditor: View {
  @Binding var look: SubtitleLook

  var body: some View {
    Toggle("Use the caption style of the Mac", isOn: $look.followsSystem)
    Slider(value: $look.size, in: SubtitleLook.sizes) {
      Text("Size")
    } minimumValueLabel: {
      Image(systemName: "textformat.size.smaller").accessibilityHidden(true)
    } maximumValueLabel: {
      Image(systemName: "textformat.size.larger").accessibilityHidden(true)
    }
    .accessibilityValue(look.size.formatted(.percent.precision(.fractionLength(0))))
    Slider(value: $look.height, in: SubtitleLook.heights) {
      Text("Height")
    } minimumValueLabel: {
      Image(systemName: "arrow.down.to.line").accessibilityHidden(true)
    } maximumValueLabel: {
      Image(systemName: "arrow.up").accessibilityHidden(true)
    }
    Group {
      SubtitleTintPicker(tint: $look.tint)
      SubtitleEdgePicker(edge: $look.edge)
    }
    .disabled(look.followsSystem)
  }
}
