import SwiftUI
import XVP

struct SubtitlePanel: View {
  let session: Session

  var body: some View {
    @Bindable var player = session.player
    PanelForm {
      VStack(alignment: .leading, spacing: 12) {
        if player.subtitleTracks.isEmpty {
          VStack(alignment: .leading, spacing: 4) {
            Label(String(localized: .macNoSubtitles), systemImage: "captions.bubble").font(
              .headline)
            Text(.macSubtitleDropHint).font(.callout).foregroundStyle(.secondary)
              .fixedSize(horizontal: false, vertical: true)
          }
          .accessibilityElement(children: .combine)
        } else {
          PanelSection(title: String(localized: .macCaptionTracks)) {
            ChoiceRow(
              title: String(localized: .macOff), isChosen: player.selectedSubtitleTrack == nil
            ) {
              session.choose(subtitles: nil, quietly: true)
            }
            ForEach(player.subtitleTracks) { track in
              ChoiceRow(
                title: track.title(in: player.subtitleTracks),
                isChosen: track.id == player.selectedSubtitleTrack?.id
              ) {
                session.choose(subtitles: track, quietly: true)
              }
            }
          }
        }
        HStack(spacing: 8) {
          Button(String(localized: .macAddFile), systemImage: "plus") {
            Task { await session.pickSubtitles() }
          }
          Button(String(localized: .macFromURLDialog), systemImage: "link") {
            session.asksForCaptionURL = true
          }
          .accessibilityLabel(String(localized: .macCaptionLink))
          .help(String(localized: .macCaptionLink))
          .disabled(session.downloadingCaptions)
        }
        .frame(maxWidth: .infinity, minHeight: 24, alignment: .leading)
        .padding(.trailing, 22)
        .overlay(alignment: .trailing) {
          if session.downloadingCaptions {
            ProgressView().controlSize(.small)
              .accessibilityLabel(String(localized: .macCaptionLink))
          }
        }
      }
      if player.selectedSubtitleTrack != nil, !player.availableSecondarySubtitles.isEmpty {
        PanelSection(title: String(localized: .macSecondarySubtitles)) {
          Picker(
            String(localized: .macSecondarySubtitles),
            selection: Binding {
              player.secondarySubtitleTrack?.id
            } set: { id in
              player.secondarySubtitleTrack = player.availableSecondarySubtitles.first {
                $0.id == id
              }
            }
          ) {
            Text(.macOff).tag(Optional<MediaTrack.ID>.none)
            ForEach(player.availableSecondarySubtitles) { track in
              Text(track.title(in: player.subtitleTracks)).tag(Optional(track.id))
            }
          }.labelsHidden()
          if player.secondarySubtitleTrack != nil {
            PanelSlider(
              title: String(localized: .macSecondaryDelay), value: $player.secondarySubtitleDelay,
              range: -10...10
            ) { Session.name(ofDelay: $0) }
          }
        }
      }
      if !session.lines.isEmpty && session.canSeek {
        CueSearch(session: session, cues: session.lines)
          .id(player.selectedSubtitleTrack?.id)
      }
      Divider()
      VStack(spacing: 8) {
        PanelSlider(
          title: String(localized: .macCaptionTiming), value: $player.subtitleDelay,
          range: min(-10, player.subtitleDelay)...max(10, player.subtitleDelay)
        ) { Session.name(ofDelay: $0) }
        HStack {
          Button {
            session.changeSubtitleDelay(by: -0.1)
          } label: {
            Image(systemName: "minus").frame(width: 14, height: 14)
          }
          .accessibilityLabel(String(localized: .macSyncEarlier))
          .help(String(localized: .macSyncEarlier))
          Button {
            session.changeSubtitleDelay(by: 0.1)
          } label: {
            Image(systemName: "plus").frame(width: 14, height: 14)
          }
          .accessibilityLabel(String(localized: .macSyncLater))
          .help(String(localized: .macSyncLater))
          Spacer()
          Button(String(localized: .macResetDelay)) { player.subtitleDelay = 0 }.disabled(
            player.subtitleDelay == 0)
        }
      }
      Divider()
      PanelSection(title: String(localized: .macAppearanceControls)) {
        SubtitleLookPanel(look: Bindable(session.preferences).subtitles)
      }
    }
  }
}

/// It is the same look for every film, so a change here is also in the settings.
private struct SubtitleLookPanel: View {
  @Binding var look: SubtitleLook

  var body: some View {
    PanelRow(title: String(localized: .macUseTheCaptionStyleOfTheMac)) {
      Toggle(String(localized: .macUseTheCaptionStyleOfTheMac), isOn: $look.followsSystem)
        .toggleStyle(.switch)
    }
    PanelSlider(
      title: String(localized: .macCaptionSize), value: $look.size, range: SubtitleLook.sizes,
      neutral: 1
    ) {
      $0.formatted(.percent.precision(.fractionLength(0)))
    }
    PanelSlider(
      title: String(localized: .macCaptionPosition), value: $look.height,
      range: SubtitleLook.heights,
      neutral: SubtitleLook().height
    ) { $0.formatted(.percent.precision(.fractionLength(0))) }
    Group {
      PanelRow(title: String(localized: .macColor)) { SubtitleTintPicker(tint: $look.tint) }
      PanelRow(title: String(localized: .macCaptionEdge)) { SubtitleEdgePicker(edge: $look.edge) }
    }
    .disabled(look.followsSystem)
  }
}

private struct SubtitleTintPicker: View {
  @Binding var tint: SubtitleLook.Tint

  var body: some View {
    Picker(String(localized: .macColor), selection: $tint) {
      ForEach(SubtitleLook.Tint.allCases, id: \.self) { Text($0.title).tag($0) }
    }
  }
}

private struct SubtitleEdgePicker: View {
  @Binding var edge: SubtitleLook.Edge

  var body: some View {
    Picker(String(localized: .macCaptionEdge), selection: $edge) {
      ForEach(SubtitleLook.Edge.allCases, id: \.self) { Text($0.title).tag($0) }
    }
  }
}

/// The same for the settings.
struct SubtitleLookEditor: View {
  @Binding var look: SubtitleLook

  var body: some View {
    Toggle(String(localized: .macUseTheCaptionStyleOfTheMac), isOn: $look.followsSystem)
    Slider(value: $look.size, in: SubtitleLook.sizes) {
      Text(String(localized: .macSize))
    } minimumValueLabel: {
      Image(systemName: "textformat.size.smaller").accessibilityHidden(true)
    } maximumValueLabel: {
      Image(systemName: "textformat.size.larger").accessibilityHidden(true)
    }
    .accessibilityValue(look.size.formatted(.percent.precision(.fractionLength(0))))
    Slider(value: $look.height, in: SubtitleLook.heights) {
      Text(String(localized: .macHeight))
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

extension SubtitleLook.Tint {
  fileprivate var title: String {
    switch self {
    case .white: String(localized: .macWhite)
    case .yellow: String(localized: .macYellow)
    case .cyan: String(localized: .macCyan)
    case .green: String(localized: .macGreen)
    }
  }
}

extension SubtitleLook.Edge {
  fileprivate var title: String {
    switch self {
    case .outline: String(localized: .macOutline)
    case .shadow: String(localized: .macShadow)
    case .box: String(localized: .macBox)
    }
  }
}
