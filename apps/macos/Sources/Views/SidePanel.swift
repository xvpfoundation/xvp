import SwiftUI

/// Slides the side panel in over the picture.
struct PanelLayer: View {
  let session: Session
  @State private var area = CGSize.zero
  @Environment(\.accessibilityReduceMotion) private var reducesMotion
  @Environment(\.titleBarHeight) private var titleBar

  /// With its distance to the edge of the window.
  static let width: CGFloat = 316

  /// Whether the panel and the controls have room next to each other. Otherwise the panel
  /// stands on the controls, and the window sees to it that it is high enough.
  static func fitsBesideControls(in width: CGFloat) -> Bool {
    width >= WindowGeometry.widthWithPanel
  }

  var body: some View {
    ZStack(alignment: .trailing) {
      Color.clear.allowsHitTesting(false)
      if session.panel != nil {
        SidePanel(session: session)
          .frame(width: width)
          .frame(maxHeight: .infinity)
          .onPane(cornerRadius: 18)
          .padding(.trailing, Layout.margin)
          .padding(.bottom, bottom)
          .padding(.top, titleBar + Layout.margin)
          .transition(reducesMotion ? .opacity : .move(edge: .trailing).combined(with: .opacity))
      }
    }
    .onGeometryChange(for: CGSize.self, of: \.size) { area = $0 }
    .animation(.panel, value: session.panel == nil)
  }

  private var width: CGFloat {
    // A film stays visible next to the panel. Music has nothing to see there.
    let isWide = session.isMusic && !Self.fitsBesideControls(in: area.width)
    return (isWide ? area.width - Layout.margin : Self.width) - Layout.margin
  }

  /// The panel keeps its place while the controls are hidden.
  private var bottom: CGFloat {
    guard !Self.fitsBesideControls(in: area.width), let controls = session.controlsFrame else {
      return Layout.margin
    }
    return controls.height + 2 * Layout.margin
  }
}

private struct SidePanel: View {
  @Bindable var session: Session

  var body: some View {
    VStack(spacing: 0) {
      HStack(spacing: 8) {
        Picker("Side panel", selection: $session.panel) {
          ForEach(Session.Panel.allCases) { panel in
            Label(panel.title, systemImage: panel.symbol).labelStyle(.iconOnly)
              .help(panel.title).tag(Optional(panel))
          }
        }
        .pickerStyle(.segmented).labelsHidden().controlSize(.large).fixedSize()
        Spacer(minLength: 0)
        Button("Close", systemImage: "xmark") { session.panel = nil }
          .buttonStyle(ControlButtonStyle(size: .small))
          .help("Close the side panel")
      }
      .padding(12)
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
        .padding(.horizontal, 14).padding(.top, 4).padding(.bottom, 16)
        .frame(maxWidth: .infinity, alignment: .leading)
    }
    .scrollBounceBehavior(.basedOnSize)
    .controlSize(.small)
    .font(.callout)
  }
}

struct PanelSection<Content: View>: View {
  let title: LocalizedStringKey
  @ViewBuilder let content: Content

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      Text(title).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
        .accessibilityAddTraits(.isHeader)
      content
    }
  }
}

/// One setting: its name on the left, and what changes it on the right.
struct PanelRow<Content: View>: View {
  let title: LocalizedStringKey
  @ViewBuilder let content: Content

  var body: some View {
    HStack {
      Text(title).accessibilityHidden(true)
      Spacer(minLength: 12)
      content.labelsHidden().fixedSize()
    }
    .frame(minHeight: 20)
  }
}

/// A slider with its name and its value. A click on the value puts it back.
struct PanelSlider: View {
  let title: LocalizedStringKey
  @Binding var value: Double
  let range: ClosedRange<Double>
  var neutral = 0.0
  let format: (Double) -> String
  @State private var width: CGFloat = 0
  /// Nil while nobody drags. The arrow keys and VoiceOver go past the normal value.
  @State private var detents: Detents?

  var body: some View {
    VStack(spacing: 3) {
      HStack {
        Text(title)
        Spacer()
        if value == neutral {
          Text(format(value)).foregroundStyle(.secondary).accessibilityHidden(true)
        } else {
          Button(format(value)) { value = neutral }
            .buttonStyle(.plain).foregroundStyle(.tint)
            .help("Put this back to normal")
            .accessibilityLabel("Put back to normal")
        }
      }
      .monospacedDigit()
      slider.labelsHidden().accessibilityValue(format(value))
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
    detents = isEdited ? Detents(scale: width / (range.upperBound - range.lowerBound)) : nil
  }

  /// A slow hand finds the normal value by itself.
  private var resting: Binding<Double> {
    Binding {
      value
    } set: { new in
      guard var detents else {
        value = new
        return
      }
      let rest = detents.move(to: new, stops: [neutral], isFree: NSEvent.isFree)
      self.detents = detents
      value = rest.value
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
        Image(systemName: "checkmark").font(.caption.weight(.bold))
          .foregroundStyle(.tint).opacity(isChosen ? 1 : 0)
        VStack(alignment: .leading, spacing: 1) {
          Text(title).lineLimit(2)
          if let detail, !detail.isEmpty {
            Text(detail).font(.caption).foregroundStyle(.secondary)
          }
        }
        Spacer(minLength: 0)
      }
      .padding(.vertical, 3).contentShape(.rect)
    }
    .buttonStyle(.plain)
    .accessibilityAddTraits(isChosen ? .isSelected : [])
  }
}
