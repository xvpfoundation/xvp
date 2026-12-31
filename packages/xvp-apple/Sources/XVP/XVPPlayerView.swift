import AVKit
import SwiftUI

private struct PlayerInputs {
  #if os(iOS) || os(macOS)
    var playPause: KeyboardShortcut?
    var mute: KeyboardShortcut?
    var hold: XVPPlayerView.HoldAction?
    var arrows = false
  #endif
}

/// AVKit controls for native playback and synchronized sample display for
/// software playback. The player owner controls the session lifetime.
public struct XVPPlayerView: View {
  #if os(tvOS)
    @Environment(\.xvpMatchesTVDisplay) private var matchesDisplay
  #endif
  private let player: XVPPlayer
  @State private var controlsHidden = false
  @State private var picture: SamplePictureInPicture?
  private let showsControls: Bool
  private let allowsPictureInPicture: Bool
  private(set) var overlayStyle = CaptionAppearance()
  private var inputs = PlayerInputs()

  #if os(iOS) || os(macOS)
    @Environment(\.locale) private var locale

    /// What a long press on the picture does.
    public enum HoldAction: Sendable {
      /// Play, or pause.
      case playPause
      /// Turn the sound off, or on again.
      case mute
      /// Go this many seconds forward, or back if the number is negative.
      case skip(seconds: Double)
    }

    /// Opt in to hardware keys on visible reader controls and one action
    /// on a 600 ms hold of the picture. AVKit keeps its own bindings.
    public func playbackInputs(
      playPause: KeyboardShortcut? = nil, mute: KeyboardShortcut? = nil,
      longPress: HoldAction? = nil
    ) -> Self {
      var view = self
      view.inputs.playPause = playPause
      view.inputs.mute = mute == playPause ? nil : mute
      view.inputs.hold = longPress
      return view
    }

    /// Give the visible reader timeline keyboard focus and five-second
    /// left and right arrow seeks. Other views keep their own key handling.
    public func directionalSeeking(_ enabled: Bool = true) -> Self {
      var view = self
      view.inputs.arrows = enabled
      return view
    }

    private var pictureGesture: AnyGesture<Bool> {
      let tap = TapGesture().map { false }
      guard inputs.hold != nil else { return AnyGesture(tap) }
      return AnyGesture(
        ExclusiveGesture(LongPressGesture(minimumDuration: 0.6), tap).map { result in
          if case .first = result { return true }
          return false
        })
    }

    private func holdPicture() {
      guard showsControls, picture?.active != true else { return }
      switch inputs.hold {
      case .playPause:
        if player.wantsPlayback { player.pause() } else { player.play() }
      case .mute: player.isMuted.toggle()
      case .skip(let seconds):
        guard seconds.isFinite, seconds != 0, player.seekableRange != nil,
          let id = player.connection
        else { return }
        Task {
          guard player.connection == id else { return }
          try? await player.skip(seconds)
        }
      case nil: break
      }
    }
  #endif

  public init(_ player: XVPPlayer, showsControls: Bool = true, allowsPictureInPicture: Bool = true)
  {
    self.player = player
    self.showsControls = showsControls
    self.allowsPictureInPicture = allowsPictureInPicture
  }

  /// Customize external text drawn by this view. The default uses a Dynamic
  /// Type headline over translucent black. Native system captions, bitmap
  /// subtitles and text already composited by the reader keep their styling.
  public func captionStyle(
    font: Font = .headline, foreground: Color = .white, background: Color = .black.opacity(0.78)
  ) -> Self {
    var view = self
    view.overlayStyle = CaptionAppearance(
      font: font, foreground: foreground, background: background)
    return view
  }

  /// The picture with its captions and, if you want them, controls.
  public var body: some View {
    VideoLayout(aspect: player.videoSizing.forcedAspect) {
      if let renderer = player.software {
        SampleView(layer: renderer.layer)
          .framed(player.videoTransform)
          #if os(iOS) || os(macOS)
            // Expose the gesture as a control without replacing the video
            // surface or swallowing the transport buttons in its overlays.
            .accessibilityRepresentation {
              if showsControls && picture?.active != true {
                let labels = ControlLabels(locale)
                // The gesture covers the picture. Its name is spoken, with no text
                // drawn over the video or its separately accessible transport.
                Button {
                  controlsHidden.toggle()
                } label: {
                  Color.clear
                }
                .accessibilityLabel(controlsHidden ? labels.showControls : labels.hideControls)
                .accessibilityValue(player.accessibleCaptions ?? "")
              } else if let caption = player.accessibleCaptions {
                Text(verbatim: caption)
              }
            }
          #else
            .accessibilityValue(player.accessibleCaptions ?? "")
          #endif
          .contentShape(.rect)
          #if os(iOS) || os(macOS)
            .gesture(
              pictureGesture.onEnded { held in
                if held { holdPicture() } else { controlsHidden.toggle() }
              },
              including: showsControls ? .all : .none
            )
          #endif
          .onChange(of: ObjectIdentifier(renderer.layer), initial: true) {
            controlsHidden = false
            picture = showsControls && allowsPictureInPicture ? player.samplePicture : nil
          }
          .onChange(of: showsControls && allowsPictureInPicture) {
            picture = showsControls && allowsPictureInPicture ? player.samplePicture : nil
          }
          .overlay(alignment: .topLeading) {
            if showsControls, let picture, picture.active {
              PictureButton(picture: picture)
                .background(.black.opacity(0.88), in: .circle).tint(.white).padding(8)
            }
          }
          .overlay(alignment: .bottom) {
            if showsControls && !controlsHidden && picture?.active != true {
              Transport(player: player, picture: picture, inputs: inputs) {
                !controlsHidden && picture?.active != true
              }
              .id(ObjectIdentifier(renderer.layer))
            }
          }
          #if os(tvOS)
            .modifier(PlaybackCommand(player: player, enabled: showsControls))
            .background {
              if matchesDisplay {
                TVDisplayHint(profile: renderer.displayProfile)
                .id(ObjectIdentifier(renderer))
              }
            }
          #endif
      } else {
        NativeView(
          player: player, gravity: player.videoSizing.gravity, showsControls: showsControls,
          allowsPictureInPicture: allowsPictureInPicture
        )
      }
    }.overlay {
      CaptionLayers(
        player: player, style: overlayStyle,
        showsControls: showsControls && (player.software == nil || !controlsHidden))
    }
  }
}

struct CaptionLayers: View {
  let player: XVPPlayer
  let style: CaptionAppearance
  let showsControls: Bool

  var body: some View {
    ZStack {
      if !player.drawsCaptions, !player.activeCues.isEmpty {
        CaptionOverlay(cues: player.activeCues, style: style, showsControls: showsControls)
      }
      if !player.secondaryCues.isEmpty {
        CaptionOverlay(
          cues: player.secondaryCues, style: style, showsControls: showsControls, secondary: true)
      }
    }
    .allowsHitTesting(false)
    #if os(iOS) || os(macOS)
      // The sample surface already carries both pieces of text.
      .accessibilityHidden(player.software != nil)
    #endif
  }
}

/// Constrain the inline renderer without replacing its controller or PiP session.
struct VideoLayout: Layout {
  let aspect: CGFloat?

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    guard let view = subviews.first else { return .zero }
    guard let aspect else { return view.sizeThatFits(proposal) }
    return Self.fitted(aspect, in: proposal, fallback: view.sizeThatFits(.unspecified))
  }

  static func fitted(_ aspect: CGFloat, in proposal: ProposedViewSize, fallback: CGSize) -> CGSize {
    let width = proposal.width.flatMap { $0.isFinite ? $0 : nil }
    let height = proposal.height.flatMap { $0.isFinite ? $0 : nil }
    let available = width ?? height.map { $0 * aspect } ?? fallback.width
    let size = min(available, height.map { $0 * aspect } ?? available)
    return CGSize(width: size, height: size / aspect)
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews,
    cache: inout ()
  ) {
    subviews.first?.place(at: bounds.origin, proposal: ProposedViewSize(bounds.size))
  }
}

struct CaptionAppearance {
  var font: Font = .headline
  var foreground: Color = .white
  var background: Color = .black.opacity(0.78)
  var window: Color = .clear
  var edge = SubtitleStyle.Edge.none
  var edgeWidth: CGFloat?

  /// What suits text of the usual size.
  static var edgeWidth: CGFloat {
    #if os(tvOS)
      2
    #else
      1
    #endif
  }

  #if os(macOS) || os(tvOS)
    var scale: CGFloat = 1

    // Before OS 26 SwiftUI cannot resolve an arbitrary font to Core Text.
    var headline: CTFont {
      #if os(tvOS)
        let font = UIFont.preferredFont(forTextStyle: .headline) as CTFont
      #else
        let font = NSFont.preferredFont(forTextStyle: .headline) as CTFont
      #endif
      return CTFontCreateCopyWithAttributes(font, CTFontGetSize(font) * scale, nil, nil)
    }
  #endif
}

extension XVPCue {
  // Retain viewer-selected fonts and colors. Never interpret a cue as
  // Markdown or turn a URL in the text into an interactive link.
  func styledText(using foreground: Color) -> AttributedString {
    var result = AttributedString(text)
    guard let decorations, decorations.count <= 64 * 3, decorations.count.isMultiple(of: 3)
    else { return result }
    let length = text.utf16.count
    for i in stride(from: 0, to: decorations.count, by: 3) {
      let start = Int(decorations[i])
      let end = Int(decorations[i + 1])
      let flags = decorations[i + 2]
      guard start < end, end <= length,
        let range = Range(NSRange(location: start, length: end - start), in: result)
      else { continue }
      if foreground == .white, let colors, colors.indices.contains(i / 3), let rgb = colors[i / 3] {
        result[range].foregroundColor = Color(
          red: Double((rgb >> 16) & 255) / 255, green: Double((rgb >> 8) & 255) / 255,
          blue: Double(rgb & 255) / 255)
      }
      var intent = InlinePresentationIntent()
      if flags & 1 != 0 { intent.insert(.stronglyEmphasized) }
      if flags & 2 != 0 { intent.insert(.emphasized) }
      if flags & 4 != 0 { result[range].underlineStyle = .single }
      if flags & 8 != 0 { intent.insert(.strikethrough) }
      result[range].inlinePresentationIntent = intent
    }
    return result
  }
}

struct CaptionOverlay: View {
  let cues: [XVPCue]
  let style: CaptionAppearance
  let showsControls: Bool
  var secondary = false
  /// How far from the bottom, if the owner knows better than this view.
  var inset: CGFloat?
  /// What is covered at the end of the lines.
  var trailing: CGFloat = 0
  var maximumHeight: CGFloat?

  #if os(macOS) || os(tvOS)
    @Environment(\.dynamicTypeSize) private var textSize

    // Honor a larger text size supplied by the host, including on tvOS.
    private var displayStyle: CaptionAppearance {
      guard textSize > .large else { return style }
      var adjusted = style
      adjusted.scale =
        1 + CGFloat(
          DynamicTypeSize.allCases.filter {
            $0 > .large && $0 <= textSize
          }.count) / 8
      if #available(macOS 26, tvOS 26, *) {
        adjusted.font = style.font.scaled(by: adjusted.scale)
      } else {
        adjusted.font = Font(adjusted.headline)
      }
      return adjusted
    }
  #else
    private var displayStyle: CaptionAppearance { style }
  #endif

  private var bottomInset: CGFloat {
    if let inset { return inset }
    #if os(tvOS)
      return showsControls ? 230 : 54
    #else
      return showsControls ? 76 : 16
    #endif
  }

  var body: some View {
    if cues.contains(where: { $0.frame != nil || (!secondary && $0.placement != nil) }) {
      PositionedCaptions(
        cues: cues, style: displayStyle, bottomInset: bottomInset, secondary: secondary)
    } else {
      basic
    }
  }

  private var basic: some View {
    GeometryReader { area in
      ForEach(Array(cues.enumerated()), id: \.offset) { _, cue in
        if !secondary, let point = cue.placement {
          label(cue.styledText(using: style.foreground))
            .visualEffect { view, geometry in
              view.offset(
                x: (0.5 - point.anchorX) * geometry.size.width,
                y: (0.5 - point.anchorY) * geometry.size.height)
            }
            .position(x: area.size.width * point.x, y: area.size.height * point.y)
        }
      }
    }
    .overlay(alignment: secondary ? .top : .bottom) {
      let plain = secondary ? cues : cues.filter { $0.placement == nil }
      if !plain.isEmpty {
        label(
          plain.reduce(into: AttributedString()) { text, cue in
            if !text.characters.isEmpty { text.append(AttributedString("\n")) }
            text.append(cue.styledText(using: style.foreground))
          }
        )
        .frame(maxHeight: maximumHeight, alignment: secondary ? .top : .bottom)
        .padding(.horizontal).padding(
          secondary ? .top : .bottom, secondary ? inset ?? 16 : bottomInset
        )
        .padding(.trailing, trailing)
      }
    }
    .clipped()
  }

  private func label(_ text: AttributedString) -> some View {
    Text(text).font(displayStyle.font).multilineTextAlignment(.center)
      .minimumScaleFactor(maximumHeight == nil ? 1 : 0.6)
      .foregroundStyle(style.foreground)
      .modifier(
        CaptionBox(style: style, verticalPadding: min(6, max(1, ((maximumHeight ?? 60) - 32) / 2))))
  }
}

#if os(tvOS)
  private struct PlaybackCommand: ViewModifier {
    let player: XVPPlayer
    let enabled: Bool

    @ViewBuilder func body(content: Content) -> some View {
      if enabled {
        content.onPlayPauseCommand {
          if player.wantsPlayback { player.pause() } else { player.play() }
        }
      } else {
        content
      }
    }
  }
#endif

private struct Transport: View {
  @Environment(\.locale) private var locale
  private var labels: ControlLabels { ControlLabels(locale) }

  let player: XVPPlayer
  let picture: SamplePictureInPicture?
  let inputs: PlayerInputs
  let visible: () -> Bool

  private func perform(_ action: @MainActor @escaping () async throws -> Void) {
    guard let session = player.connection else { return }
    Task {
      guard session == player.connection else { return }
      try? await action()
    }
  }

  var body: some View {
    HStack {
      Button {
        if player.wantsPlayback { player.pause() } else { player.play() }
      } label: {
        Image(systemName: player.wantsPlayback ? "pause.fill" : "play.fill")
          .frame(width: 44, height: 44)
      }
      #if os(iOS) || os(macOS)
        .keyboardShortcut(inputs.playPause)
      #endif
      .accessibilityLabel(
        labels.transport(playing: player.wantsPlayback, ended: player.state == .ended))
      if let range = player.seekableRange, range.lowerBound < range.upperBound {
        #if os(tvOS)
          Button {
            perform { try await player.skip(-10) }
          } label: {
            Image(systemName: "gobackward.10")
          }.accessibilityLabel(labels.skip(by: -10))
          XVPPlaybackTimeline(player: player, range: range)
          Button {
            perform { try await player.skip(10) }
          } label: {
            Image(systemName: "goforward.10")
          }.accessibilityLabel(labels.skip(by: 10))
        #else
          if inputs.arrows {
            DirectionalTimeline(player: player, range: range, visible: visible)
          } else {
            PlaybackScrubber(player: player, range: range)
          }
        #endif
        if player.isLive {
          Button(labels.goLive) { perform { try await player.goLive() } }
            .font(.caption.bold()).fixedSize().frame(minHeight: 44)
        }
      } else {
        Spacer(minLength: 0)
        if player.isLive {
          Text(verbatim: labels.live).font(.caption.bold()).foregroundStyle(.white)
          Spacer(minLength: 0)
        }
      }
      if let picture, picture.controller != nil { PictureButton(picture: picture) }
      Button {
        player.isMuted.toggle()
      } label: {
        Image(systemName: player.isMuted ? "speaker.slash.fill" : "speaker.wave.2.fill")
          .frame(width: 44, height: 44)
      }
      #if os(iOS) || os(macOS)
        .keyboardShortcut(inputs.mute)
      #endif
      .accessibilityLabel(player.isMuted ? labels.unmute : labels.mute)
    }
    #if os(tvOS)
      .padding(32).background(.black.opacity(0.6), in: .capsule)
      .padding(.horizontal, 80).padding(.bottom, 54)
    #else
      .padding(.horizontal, 8).background(.black.opacity(0.88), in: .capsule).tint(.white).padding(
        8)
    #endif
  }
}

#if os(iOS) || os(macOS)
  private struct DirectionalTimeline: View {
    let player: XVPPlayer
    let range: ClosedRange<Double>
    let visible: () -> Bool
    @FocusState private var focused: Bool
    @State private var mounted = false

    var body: some View {
      PlaybackScrubber(player: player, range: range)
        .focusable()
        .focused($focused)
        .onAppear {
          mounted = true
          focused = true
        }
        .onDisappear {
          mounted = false
          focused = false
        }
        .onKeyPress(keys: [.leftArrow, .rightArrow], phases: [.down, .repeat]) { press in
          guard focused,
            press.modifiers.intersection([.command, .shift, .control, .option]).isEmpty
          else { return .ignored }
          return seek(press.key, requiresFocus: true) ? .handled : .ignored
        }
        #if os(iOS)
          // Dismissing a text-entry alert can leave iOS without keyboard
          // focus. Bind the same commands while this timeline is visible.
          .background {
            if !focused {
              Button {
                _ = seek(.leftArrow)
              } label: {
                EmptyView()
              }
              .keyboardShortcut(.leftArrow, modifiers: [])
              Button {
                _ = seek(.rightArrow)
              } label: {
                EmptyView()
              }
              .keyboardShortcut(.rightArrow, modifiers: [])
            }
          }
        #endif
    }

    private func seek(_ key: KeyEquivalent, requiresFocus: Bool = false) -> Bool {
      guard mounted, visible(), let connection = player.connection else { return false }
      let delta = key == .leftArrow ? -5.0 : 5.0
      let time = (player.requestedPosition ?? player.currentTime) + delta
      let target = PlaybackScrubber.destination(time, in: range, paused: !player.wantsPlayback)
      Task {
        guard mounted, visible(), !requiresFocus || focused, player.connection == connection else {
          return
        }
        try? await player.seek(to: target)
      }
      return true
    }
  }
#endif

private struct PictureButton: View {
  @Environment(\.locale) private var locale
  private var labels: ControlLabels { ControlLabels(locale) }

  let picture: SamplePictureInPicture

  var body: some View {
    Button {
      picture.toggle()
    } label: {
      Image(systemName: picture.active ? "pip.exit" : "pip.enter")
        .frame(width: 44, height: 44)
    }
    .disabled(picture.transitioning)
    .accessibilityLabel(picture.active ? labels.exitPip : labels.enterPip)
    .accessibilityIdentifier("xvp.pip")
    .alert(
      labels.enterPip,
      isPresented: Binding(
        get: { picture.failure != nil },
        set: { if !$0 { picture.failure = nil } }
      )
    ) {
      Button(labels.dismiss, role: .cancel) {}
    } message: {
      Text(verbatim: labels.failure(picture.failure ?? ""))
    }
  }
}

#Preview {
  XVPPlayerView(XVPPlayer()).aspectRatio(16 / 9, contentMode: .fit)
}
