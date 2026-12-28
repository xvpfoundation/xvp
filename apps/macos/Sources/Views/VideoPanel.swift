import SwiftUI
import XVP

struct VideoPanel: View {
  let session: Session

  var body: some View {
    let player = session.player
    PanelForm {
      if player.videoTracks.count > 1 {
        PanelSection(title: String(localized: .macQuality)) {
          ChoiceRow(
            title: String(localized: .macAutomatic), isChosen: player.selectedVideoTrack == nil
          ) {
            player.selectedVideoTrack = nil
          }
          ForEach(player.videoTracks.reversed()) { track in
            ChoiceRow(
              title: track.title(in: player.videoTracks),
              detail: track.id == player.currentVideoTrack?.id
                ? String(localized: .macPlaying) : nil,
              isChosen: track.id == player.selectedVideoTrack?.id
            ) { player.selectedVideoTrack = track }
          }
        }
      }
      if !session.isBroadcast {
        PanelSlider(
          title: String(localized: .macPlaybackSpeed),
          value: Binding {
            player.rate
          } set: {
            session.setSpeed(($0 * 20).rounded() / 20, quietly: true)
          }, range: 0.25...4, neutral: 1, format: { Session.name(ofSpeed: $0) })
        Divider()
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
      PanelSection(title: String(localized: .macPicture)) {
        PanelRow(title: String(localized: .macAspectRatio)) {
          Picker(String(localized: .macAspectRatio), selection: $session.picture.shape) {
            ForEach(PictureSettings.Shape.allCases) { Text($0.title).tag($0) }
          }
        }
        PanelRow(title: String(localized: .macRotation)) {
          HStack {
            Button(String(localized: .macTurnLeft), systemImage: "rotate.left") {
              session.turn(clockwise: false)
            }
            .help(String(localized: .macTurnThePictureToTheLeft))
            Button(String(localized: .macTurnRight), systemImage: "rotate.right") {
              session.turn(clockwise: true)
            }
            .help(String(localized: .macTurnThePictureToTheRight))
          }
          .labelStyle(.iconOnly)
        }
        PanelRow(title: String(localized: .macMirror)) {
          Toggle(String(localized: .macMirror), isOn: $session.picture.isMirrored)
        }
        PanelRow(title: String(localized: .macFillTheWindow)) {
          Toggle(String(localized: .macFillTheWindow), isOn: $session.picture.fills)
        }
        PanelSlider(
          title: String(localized: .macZoomAction),
          value: Binding {
            session.picture.zoom
          } set: {
            session.zoom(to: $0, quietly: true)
          }, range: PictureSettings.zooms, neutral: 1
        ) { $0.formatted(.percent.precision(.fractionLength(0))) }
      }
      .toggleStyle(.switch)
      Divider()
      PanelSection(title: String(localized: .macColor)) {
        PanelSlider(
          title: String(localized: .macBrightness), value: $session.picture.colors.brightness,
          range: -0.5...0.5,
          format: Self.percent)
        PanelSlider(
          title: String(localized: .macContrast), value: $session.picture.colors.contrast,
          range: 0.5...1.5, neutral: 1
        ) { Self.percent($0 - 1) }
        PanelSlider(
          title: String(localized: .macSaturation), value: $session.picture.colors.saturation,
          range: 0...2, neutral: 1
        ) { Self.percent($0 - 1) }
      }
      Button(String(localized: .macResetPicture)) { session.picture = PictureSettings() }
        .disabled(session.picture == PictureSettings())
        .frame(maxWidth: .infinity, alignment: .trailing)
    }
  }

  static func percent(_ value: Double) -> String {
    value.formatted(
      .percent.precision(.fractionLength(0)).sign(strategy: .always(includingZero: false)))
  }
}
