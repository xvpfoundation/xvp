import SwiftUI
import XVP

struct SubtitlePanel: View {
  let session: Session

  var body: some View {
    ScrollViewReader { reader in
      form(reader)
    }
  }

  private func form(_ reader: ScrollViewProxy) -> some View {
    let player = session.player
    return PanelForm {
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
          SecondarySubtitlePicker(player: player).labelsHidden()
          if player.secondarySubtitleTrack != nil {
            PanelSlider(
              title: String(localized: .macSecondaryDelay),
              value: Binding(
                get: { player.secondarySubtitleDelay },
                set: { session.setDelay($0, secondary: true) }),
              range: -10...10
            ) { Session.name(ofDelay: $0) }
          }
        }
      }
      if !session.lines.isEmpty && session.canSeek {
        CueSearch(session: session, cues: session.lines, reader: reader)
          .id(player.selectedSubtitleTrack?.id)
      }
      Divider()
      VStack(spacing: 8) {
        PanelSlider(
          title: String(localized: .macCaptionTiming),
          value: Binding(get: { player.subtitleDelay }, set: { session.setDelay($0) }),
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
          Button(String(localized: .macResetDelay)) { session.setDelay(0) }.disabled(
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
    SubtitleSample(look: look)
    Toggle(String(localized: .macUseTheCaptionStyleOfTheMac), isOn: $look.followsSystem)
    adjustment(
      String(localized: .macSize), label: String(localized: .macCaptionSize),
      value: $look.size, range: SubtitleLook.sizes)
    adjustment(
      String(localized: .macHeight), label: String(localized: .macCaptionPosition),
      value: $look.height, range: SubtitleLook.heights)
    Group {
      SubtitleTintPicker(tint: $look.tint)
      SubtitleEdgePicker(edge: $look.edge)
    }
    .disabled(look.followsSystem)
  }

  private func adjustment(
    _ title: String, label: String, value: Binding<Double>, range: ClosedRange<Double>
  ) -> some View {
    let percent = value.wrappedValue.formatted(.percent.precision(.fractionLength(0)))
    return LabeledContent {
      HStack {
        Slider(value: value, in: range) { Text(label) }
          .labelsHidden()
          .accessibilityValue(percent)
        Text(percent).monospacedDigit().foregroundStyle(.secondary)
          .frame(minWidth: 48, alignment: .trailing).accessibilityHidden(true)
      }
    } label: {
      Text(title).accessibilityHidden(true)
    }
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

struct SubtitleSample: View {
  let look: SubtitleLook

  var body: some View {
    let size = 14 * look.size
    let style = look.followsSystem ? SubtitleStyle.system(size: size) : look.style(size: size)
    let outline = style.edge == .outline
    let edge = style.edgeWidth ?? 1
    LinearGradient(
      colors: [.indigo, .gray, .black], startPoint: .topLeading, endPoint: .bottomTrailing
    )
    .frame(height: 124)
    .overlay(alignment: .bottom) {
      Text(.macSampleLine)
        .font(style.font).foregroundStyle(style.foreground)
        .multilineTextAlignment(.center)
        .shadow(
          color: style.edge == .none ? .clear : .black, radius: outline ? 0 : edge, x: edge, y: edge
        )
        .shadow(color: outline ? .black : .clear, radius: 0, x: -edge, y: -edge)
        .padding(.horizontal, 4)
        .background(style.background)
        .background(style.window)
        .padding(.horizontal, 8)
        .padding(.bottom, max(6, 124 * look.height))
    }
    .clipShape(.rect(cornerRadius: 8))
    .accessibilityHidden(true)
  }
}
