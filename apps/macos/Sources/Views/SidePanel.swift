import SwiftUI

/// Slides the side panel in over the picture.
struct PanelLayer: View {
  let session: Session
  @State private var area = CGSize.zero
  @Environment(\.accessibilityReduceMotion) private var reducesMotion
  @Environment(\.titleBarHeight) private var titleBar

  /// With its distance to the edge of the window.
  static let width: CGFloat = 316
  static let returnHeight: CGFloat = 44

  /// Whether the panel and the controls have room next to each other. Otherwise the panel
  /// stands on the controls, and the window sees to it that it is high enough.
  static func fitsBesideControls(in width: CGFloat) -> Bool {
    width >= WindowGeometry.widthWithPanel
  }

  /// A line can fit beside the panel even when the controls have to go below it.
  static func subtitleInset(in width: CGFloat) -> CGFloat {
    width - Self.width >= 200 ? Self.width : 0
  }

  var body: some View {
    ZStack(alignment: .trailing) {
      Color.clear.allowsHitTesting(false)
      if session.panel != nil {
        let space = panelInsets
        SidePanel(
          session: session, compact: area.height - space.top - space.bottom < 260
        )
        .frame(width: width)
        .frame(maxHeight: .infinity)
        .clipShape(ContainerRelativeShape())
        .onPane(cornerRadius: 24)
        .padding(.trailing, Layout.margin)
        .padding(.bottom, space.bottom)
        .padding(.top, space.top)
        .transition(reducesMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
      }
    }
    .onGeometryChange(for: CGSize.self, of: \.size) { area = $0 }
    .animation(reducesMotion ? nil : .panel, value: session.panel == nil)
  }

  private var width: CGFloat {
    // A film stays visible next to the panel. Music has nothing to see there.
    let isWide = session.isMusic && !Self.fitsBesideControls(in: area.width)
    return (isWide ? area.width - Layout.margin : Self.width)
      - Layout.margin
  }

  /// The panel keeps its place while the controls are hidden.
  private var panelInsets: (top: CGFloat, bottom: CGFloat) {
    let top = titleBar + Layout.margin
    guard !Self.fitsBesideControls(in: area.width) else { return (top, Layout.margin) }
    let bottom = (session.controlsFrame?.height ?? 0) + 2 * Layout.margin
    if session.player.pictureInPicture.isActive {
      return (Self.subtitleInset(in: area.width) == 0 ? top + Self.returnHeight : top, bottom)
    }
    // In a portrait film, leave two lines below the panel and the second language above it.
    guard Self.subtitleInset(in: area.width) == 0, !session.isMusic,
      session.player.selectedSubtitleTrack != nil
    else { return (top, bottom) }
    let look = session.preferences.subtitles
    let lines = look.letterSize(for: session.pictureSize, in: area) * 2.6
    let above = session.player.secondarySubtitleTrack == nil ? top : max(top, lines + 24)
    let below = max(bottom, area.height * look.height + Layout.margin) + lines
    return (above, max(bottom, min(below, area.height - above - 110)))
  }
}

private struct SidePanel: View {
  @Bindable var session: Session
  let compact: Bool
  @AccessibilityFocusState private var pickerFocused: Bool
  @Environment(\.accessibilityVoiceOverEnabled) private var voiceOver

  private var showsBookmark: Bool {
    session.panel == .chapters && session.canMark
      && (!session.chapters.isEmpty || !session.markers.isEmpty)
  }

  var body: some View {
    VStack(spacing: 0) {
      HStack(spacing: 12) {
        Picker(String(localized: .macSidePanel), selection: $session.panel) {
          ForEach(Session.Panel.allCases) { panel in
            Label(panel.title, systemImage: panel.symbol).labelStyle(.iconOnly)
              .help(panel.title).tag(Optional(panel))
          }
        }
        .pickerStyle(.segmented).labelsHidden()
        .accessibilityFocused($pickerFocused)
        .onAppear {
          if voiceOver && !session.wantsLineSearch { pickerFocused = true }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        if compact && showsBookmark {
          AddBookmarkButton(session: session)
            .labelStyle(.iconOnly).buttonBorderShape(.circle)
            .help(String(localized: .macBookmarkDialog))
        }
        Button(String(localized: .macClose), systemImage: "xmark") { session.panel = nil }
          .labelStyle(.iconOnly).buttonBorderShape(.circle)
          .help(String(localized: .macCloseTheSidePanel))
      }
      .controlSize(.large)
      .padding(.horizontal, 14).padding(.vertical, compact ? 8 : 12)
      if !compact, let panel = session.panel {
        HStack(spacing: 8) {
          Text(panel.title).font(.title3.weight(.semibold)).accessibilityAddTraits(.isHeader)
          Spacer(minLength: 0)
          if panel == .playlist {
            Text(String(localized: .macPlaylistCount(session.queue.items.count)))
              .font(.callout.monospacedDigit()).foregroundStyle(.secondary)
          } else if showsBookmark {
            AddBookmarkButton(session: session).controlSize(.small)
          }
        }
        .frame(minHeight: 22)
        .padding(.horizontal, 16).padding(.bottom, 10)
      }
      Divider()
      switch session.panel {
      case .playlist: PlaylistPanel(session: session)
      case .chapters: ChapterPanel(session: session)
      case .video: VideoPanel(session: session)
      case .audio: AudioPanel(session: session)
      case .subtitles: SubtitlePanel(session: session)
      case nil: EmptyView()
      }
    }
    .frame(maxHeight: .infinity, alignment: .top)
    .contentShape(.rect)
    .focusSection()
    .onHover { session.chrome.hold(.panel, $0) }
    .onDisappear { session.chrome.hold(.panel, false) }
  }
}

/// What the panels with settings have in common.
struct PanelForm<Content: View>: View {
  @ViewBuilder let content: Content

  var body: some View {
    ScrollView {
      VStack(alignment: .leading, spacing: 18) { content }
        .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 18)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .scrollBounceBehavior(.basedOnSize)
    .controlSize(.small)
    .font(.body)
  }
}

struct PanelSection<Content: View>: View {
  let title: String
  @ViewBuilder let content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(title).font(.headline)
        .accessibilityAddTraits(.isHeader)
      content
    }
  }
}

/// Give a setting and its control the same baseline when there is room.
struct PanelRow<Content: View>: View {
  let title: String
  @ViewBuilder let content: Content

  var body: some View {
    let label = Text(title).fixedSize(horizontal: false, vertical: true).accessibilityHidden(true)
    let controls = HStack { content.labelsHidden() }
    ViewThatFits(in: .horizontal) {
      HStack {
        label
        Spacer(minLength: 8)
        controls.fixedSize()
      }
      VStack(alignment: .leading, spacing: 6) {
        label
        controls
      }
    }
    // A native switch first measures at 24 points, then adopts the small control size.
    .frame(minHeight: 24)
  }
}

/// A slider with its name and its value. A click on the value puts it back.
struct PanelSlider: View {
  let title: String
  @Binding var value: Double
  let range: ClosedRange<Double>
  var neutral = 0.0
  var fineAdjustment: (step: Double, help: String)?
  let format: (Double) -> String
  @State private var draft: Double?
  @State private var width: CGFloat = 0
  /// Nil while nobody drags. The arrow keys and VoiceOver go past the normal value.
  @State private var detents: Detents?
  private var displayed: Double { draft ?? value }

  var body: some View {
    VStack(spacing: 5) {
      HStack(spacing: 8) {
        Text(title).accessibilityHidden(true)
        Spacer(minLength: 0)
        if displayed == neutral {
          Text(format(displayed)).foregroundStyle(.secondary).accessibilityHidden(true)
        } else {
          Button(format(displayed)) { value = neutral }
            .buttonStyle(.plain).foregroundStyle(.tint)
            .help(String(localized: .macPutThisBackToNormal))
            .accessibilityLabel(String(localized: .macResetAdjustment(title)))
            .accessibilityValue(format(displayed))
        }
        if let fineAdjustment {
          Stepper(value: resting, in: range, step: fineAdjustment.step) { Text(title) }
            .labelsHidden()
            .accessibilityValue(format(displayed))
            .help(fineAdjustment.help)
        }
      }
      .monospacedDigit()
      Group {
        if let fineAdjustment {
          slider.help(fineAdjustment.help)
        } else {
          slider
        }
      }
      .labelsHidden()
      .accessibilityValue(format(displayed))
      .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
    }
  }

  /// The bar starts at the normal value, which is often in the middle.
  @ViewBuilder private var slider: some View {
    if #available(macOS 26, *) {
      Slider(value: resting, in: range, neutralValue: neutral) {
        Text(title)
      } onEditingChanged: {
        edit($0)
      }
    } else {
      Slider(value: resting, in: range) {
        Text(title)
      } onEditingChanged: {
        edit($0)
      }
    }
  }

  private func edit(_ isEdited: Bool) {
    if !isEdited, let draft {
      value = draft
      self.draft = nil
    }
    detents = isEdited ? Detents(scale: width / (range.upperBound - range.lowerBound)) : nil
  }

  /// A slow hand finds the normal value by itself.
  private var resting: Binding<Double> {
    Binding {
      displayed
    } set: { new in
      let adjusted = fineAdjustment.map { (new / $0.step).rounded() * $0.step } ?? new
      guard var detents else {
        value = adjusted
        return
      }
      let rest = detents.move(to: adjusted, stops: [neutral], isFree: NSEvent.isFree)
      self.detents = detents
      // An audio adjustment refills the renderer. Commit it once on release.
      if fineAdjustment != nil {
        draft = rest.value
      } else {
        value = rest.value
      }
      if rest.arrives { Haptics.align() }
    }
  }
}

/// Tracks to choose from, with a check mark next to the one that plays.
struct ChoiceRow: View {
  let title: String
  var detail: String?
  let isChosen: Bool
  let choose: () -> Void

  var body: some View {
    Button(action: choose) {
      HStack(alignment: .firstTextBaseline, spacing: 8) {
        VStack(alignment: .leading, spacing: 1) {
          Text(title).lineLimit(2)
          if let detail, !detail.isEmpty {
            Text(detail).font(.caption).foregroundStyle(.secondary)
          }
        }
        Spacer(minLength: 0)
        Image(systemName: "checkmark").font(.body.weight(.semibold)).accessibilityHidden(true)
          .foregroundStyle(.tint).opacity(isChosen ? 1 : 0)
      }
      .frame(minHeight: 24).contentShape(.rect)
    }
    .buttonStyle(.plain)
    .help(title)
    .accessibilityAddTraits(isChosen ? .isSelected : [])
  }
}
