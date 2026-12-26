import SwiftUI
import XVP

struct VideoPanel: View {
  let session: Session

  var body: some View {
    let player = session.player
    PanelForm {
      if player.videoTracks.count > 1 {
        PanelSection(title: "Quality") {
          ChoiceRow(title: "Automatic", isChosen: player.selectedVideoTrack == nil) {
            player.selectedVideoTrack = nil
          }
          ForEach(player.videoTracks.reversed()) { track in
            ChoiceRow(
              title: track.name, detail: track.id == player.currentVideoTrack?.id ? "Playing" : nil,
              isChosen: track.id == player.selectedVideoTrack?.id
            ) { player.selectedVideoTrack = track }
          }
        }
      }
      if !session.isBroadcast {
        PanelSection(title: "Speed") {
          PanelSlider(
            title: "Playback speed",
            value: Binding {
              player.rate
            } set: {
              session.setSpeed(($0 * 20).rounded() / 20, quietly: true)
            }, range: 0.25...4, neutral: 1, format: { Session.name(ofSpeed: $0) })
        }
      }
      PictureSections(session: session).disabled(player.pictureSize == nil)
    }
  }
}

/// What makes sense only with a picture.
private struct PictureSections: View {
  @Bindable var session: Session

  var body: some View {
    Group {
      PanelSection(title: "Picture") {
        PanelRow(title: "Shape") {
          Picker("Shape", selection: $session.picture.shape) {
            ForEach(PictureSettings.Shape.allCases) { Text($0.rawValue).tag($0) }
          }
        }
        PanelRow(title: "Turn") {
          HStack {
            Button("Turn left", systemImage: "rotate.left") { session.turn(clockwise: false) }
              .help("Turn the picture to the left")
            Button("Turn right", systemImage: "rotate.right") { session.turn(clockwise: true) }
              .help("Turn the picture to the right")
          }
          .labelStyle(.iconOnly)
        }
        PanelRow(title: "Mirror") { Toggle("Mirror", isOn: $session.picture.isMirrored) }
        PanelRow(title: "Fill the window") {
          Toggle("Fill the window", isOn: $session.picture.fills)
        }
        PanelSlider(
          title: "Zoom",
          value: Binding {
            session.picture.zoom
          } set: {
            session.zoom(to: $0, quietly: true)
          }, range: PictureSettings.zooms, neutral: 1
        ) { $0.formatted(.percent.precision(.fractionLength(0))) }
      }
      .toggleStyle(.switch)
      PanelSection(title: "Color") {
        PanelSlider(
          title: "Brightness", value: $session.picture.colors.brightness, range: -0.5...0.5,
          format: Self.percent)
        PanelSlider(
          title: "Contrast", value: $session.picture.colors.contrast, range: 0.5...1.5, neutral: 1
        ) { Self.percent($0 - 1) }
        PanelSlider(
          title: "Saturation", value: $session.picture.colors.saturation, range: 0...2, neutral: 1
        ) { Self.percent($0 - 1) }
      }
      Button("Reset Picture") { session.picture = PictureSettings() }
        .disabled(session.picture == PictureSettings())
    }
  }

  static func percent(_ value: Double) -> String {
    value.formatted(
      .percent.precision(.fractionLength(0)).sign(strategy: .always(includingZero: false)))
  }
}
