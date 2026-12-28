import AVFoundation
import SwiftUI
import Translation
import XVP

/// Everything in the window of a film.
struct PlayerScreen: View {
  let session: Session
  @State private var titleBar: CGFloat = 0
  @State private var canvasWidth: CGFloat = 0

  var body: some View {
    ZStack {
      PictureArea(session: session)
      if session.isMusic { MusicView(session: session) }
      Stage(session: session)
      if session.player.pictureInPicture.isActive {
        ZStack {
          Color.black
          VStack(spacing: 16) {
            Image(systemName: "pip").font(.system(size: 42, weight: .light)).accessibilityHidden(
              true)
            Button(String(localized: .macReturnToWindow), systemImage: "pip.exit") {
              session.player.pictureInPicture.stop()
            }
            .buttonStyle(.bordered).controlSize(.large)
            if !session.player.searchableCues.isEmpty
              || session.player.secondarySubtitleTrack != nil
            {
              Text(.macPreviewNotAvailable).font(.callout).multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
              Text(
                (session.player.cues + session.player.secondaryCues).map(\.text).joined(
                  separator: "\n")
              )
              .multilineTextAlignment(.center).lineLimit(4)
            }
          }.padding(.horizontal, 18).padding(.bottom, 72)
        }
      }
      TitleBackground(chrome: session.chrome)
      if let failure = session.failure { FailureView(session: session, error: failure) }
      WaitingView(player: session.player)
      ControllerLayer(session: session)
      if !session.player.pictureInPicture.isActive {
        UpNext(session: session)
          .padding(
            .trailing,
            session.panel == nil || !PanelLayer.fitsBesideControls(in: canvasWidth)
              ? 0 : PanelLayer.width)
      }
      Notes(session: session)
      PanelLayer(session: session)
    }
    .onGeometryChange(for: CGFloat.self) {
      $0.size.width
    } action: {
      canvasWidth = $0
    }
    .background(.black)
    .ignoresSafeArea()
    .background {
      Color.clear.onGeometryChange(for: CGFloat.self) {
        $0.safeAreaInsets.top
      } action: {
        titleBar = $0
      }
    }
    .environment(\.titleBarHeight, session.isFullScreen ? 0 : titleBar)
    .tint(.brand)
    .modifier(HeldControls(session: session))
    .onChange(of: session.preferences.skip, initial: true) { _, seconds in
      session.player.skipInterval = Double(seconds)
    }
    .modifier(SessionAlerts(session: session))
    .modifier(MediaDrop(session: session))
  }
}

/// The picture with its subtitles, the way the viewer wants to see them.
private struct PictureArea: View {
  let session: Session
  @State private var size = CGSize.zero

  var body: some View {
    let picture = session.picture
    let look = session.preferences.subtitles
    let letters = letterSize * look.size
    let inset = inset(for: letters)
    PlayerView(session.player) {}
      .videoScaling(picture.fills ? .fill : .fit)
      .videoAspectRatio(picture.shape.ratio)
      .videoTransform(picture.transform)
      .videoColors(picture.colors)
      .subtitleStyle(look.followsSystem ? nil : look.style(size: letters))
      .subtitleSize(letters)
      .subtitleInset(inset, trailing: covered)
      .onGeometryChange(for: CGSize.self) {
        $0.size
      } action: {
        size = $0
      }
      .accessibilityElement(children: .ignore)
      .accessibilityLabel(session.title)
      .accessibilityHidden(session.isMusic)
      .overlay(alignment: .top) {
        if !session.player.pictureInPicture.isActive, !session.player.secondaryCues.isEmpty {
          let style =
            look.followsSystem ? SubtitleStyle.system(size: letters) : look.style(size: letters)
          Text(session.player.secondaryCues.map(\.text).joined(separator: "\n"))
            .font(style.font).foregroundStyle(style.foreground).multilineTextAlignment(.center)
            .padding(.horizontal, 8).padding(.vertical, 4)
            .background(.black.opacity(0.75), in: .rect(cornerRadius: 6))
            .padding(.horizontal, 16).padding(.top, session.chrome.isVisible ? 48 : 16)
            .padding(.trailing, covered).allowsHitTesting(false)
        }
      }
      .overlay(alignment: .bottom) {
        SubtitleTranslation(session: session)
          .padding(.bottom, inset + letters * 1.5).padding(.trailing, covered)
      }
  }

  /// The panel would hide the end of a line.
  private var covered: CGFloat {
    session.panel != nil && PanelLayer.fitsBesideControls(in: size.width)
      ? PanelLayer.width : 0
  }

  /// Subtitles grow with the picture, as they do in a cinema.
  private var letterSize: CGFloat {
    guard let picture = session.pictureSize, picture.height > 0, size.height > 0 else { return 18 }
    let visible = AVMakeRect(aspectRatio: picture, insideRect: CGRect(origin: .zero, size: size))
    return max(13, min(visible.height, visible.width * 0.75) * 0.05)
  }

  /// They go above the controls, unless two lines fit below them.
  private func inset(for letters: CGFloat) -> CGFloat {
    let own = size.height * session.preferences.subtitles.height
    guard session.chrome.isVisible, let controls = session.controlsFrame, !session.isMusic,
      size.height - controls.maxY < own + letters * 2.6
    else { return own }
    return max(own, size.height - controls.minY + 10)
  }
}

/// The translation of the system points at the subtitles, and leaves them and the controls free.
private struct SubtitleTranslation: View {
  let session: Session

  var body: some View {
    let isShown = Binding {
      session.translated != nil
    } set: {
      if !$0 { session.endTranslation() }
    }
    Color.clear.frame(width: 1, height: 1)
      .translationPresentation(
        isPresented: isShown, text: session.translated ?? "", arrowEdge: .top
      )
      .allowsHitTesting(false)
      .accessibilityHidden(true)
  }
}

extension SubtitleLook {
  func style(size: CGFloat) -> SubtitleStyle {
    var style = SubtitleStyle(font: .system(size: size, weight: .semibold), background: .clear)
    style.foreground =
      switch tint {
      case .white: .white
      case .yellow: Color(red: 1, green: 0.88, blue: 0.3)
      case .cyan: Color(red: 0.5, green: 0.95, blue: 1)
      case .green: Color(red: 0.55, green: 1, blue: 0.6)
      }
    switch edge {
    case .outline: style.edge = .outline
    case .shadow: style.edge = .shadow
    case .box: style.background = .black.opacity(0.72)
    }
    style.edgeWidth = max(1, size / 22)
    return style
  }
}

/// Makes the title readable over a bright picture.
private struct TitleBackground: View {
  let chrome: Chrome
  @Environment(\.titleBarHeight) private var height
  @Environment(\.colorScheme) private var scheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.accessibilityReduceTransparency) private var solid
  @Environment(\.colorSchemeContrast) private var contrast

  var body: some View {
    let backing: Color = scheme == .dark ? .black : .white
    Group {
      if solid || contrast == .increased {
        backing.frame(height: height)
      } else {
        LinearGradient(
          colors: [backing.opacity(0.68), backing.opacity(0.38), .clear], startPoint: .top,
          endPoint: .bottom
        )
        .frame(height: height * 2)
      }
    }
    .frame(maxHeight: .infinity, alignment: .top)
    .opacity(chrome.isVisible ? 1 : 0)
    .animation(reduceMotion ? nil : .chrome, value: chrome.isVisible)
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }
}

/// Shows that something is on its way, but not for a wait that nobody notices.
private struct WaitingView: View {
  let player: Player
  @State private var isLong = false

  var body: some View {
    let isWaiting = player.status.isWaiting
    ZStack {
      if isWaiting, isLong {
        ProgressView { if isReconnecting { Text(String(localized: .macReconnecting)) } }
          .controlSize(.large).padding(14).onPane(cornerRadius: 30)
          .accessibilityElement(children: .ignore)
          .accessibilityLabel(
            isReconnecting
              ? String(localized: .macReconnectingAction) : String(localized: .macLoading)
          )
          .transition(.opacity)
      }
    }
    .allowsHitTesting(false)
    .animation(.easeInOut(duration: 0.2), value: isWaiting && isLong)
    .task(id: isWaiting) {
      isLong = false
      guard isWaiting else { return }
      try? await Task.sleep(for: .milliseconds(600))
      guard !Task.isCancelled else { return }
      isLong = true
      if !isReconnecting {
        AccessibilityNotification.Announcement(String(localized: .macLoading)).post()
      }
    }
    .onChange(of: isReconnecting) {
      if isReconnecting {
        AccessibilityNotification.Announcement(String(localized: .macReconnectingAction)).post()
      }
    }
  }

  private var isReconnecting: Bool {
    if case .reconnecting = player.status { true } else { false }
  }
}

private struct FailureView: View {
  let session: Session
  let error: PlaybackError
  @Environment(\.appearsActive) private var isActive

  var body: some View {
    ContentUnavailableView {
      Label(String(localized: .macCannotPlay(session.title)), systemImage: "play.slash")
    } description: {
      Text(error.macDescription)
    } actions: {
      if case .missing = error.reason, let url = session.url, url.isFileURL {
        Button(String(localized: .macFindFile), systemImage: "folder") {
          Task { await Windows.shared.locateMissingFile(in: session) }
        }.buttonStyle(.borderedProminent)
      } else if error.reason == .invalidSource {
        Button(String(localized: .macReopenLocation), systemImage: "link") {
          Windows.shared.address(privately: session.isPrivate)
        }.buttonStyle(.borderedProminent)
      } else if error.reason != .unsupported && error.reason != .damaged {
        Button(String(localized: .macTryAgain)) { session.tryAgain() }.buttonStyle(
          .borderedProminent
        )
        .foregroundStyle(isActive ? AnyShapeStyle(.black) : AnyShapeStyle(.primary))
      }
      if session.queue.hasNext { Button(String(localized: .macPlayNext)) { session.playNext() } }
      Button(String(localized: .macOpenAnotherFile)) {
        Task { await Windows.shared.pickFiles(privately: session.isPrivate) }
      }
    }
    .padding(.bottom, 24)
    .frame(maxWidth: .infinity, maxHeight: .infinity)
    // The last picture of a film that broke off would lie behind the words.
    .background(.black)
  }
}

/// Keeps the controls while somebody needs them.
private struct HeldControls: ViewModifier {
  let session: Session
  @Environment(\.accessibilityVoiceOverEnabled) private var hasVoiceOver
  @Environment(\.accessibilitySwitchControlEnabled) private var hasSwitchControl

  func body(content: Content) -> some View {
    let center = NotificationCenter.default
    content
      .onReceive(center.publisher(for: NSMenu.didBeginTrackingNotification)) { _ in
        // Menus of the menu bar are also open while somebody reads them.
        if Windows.shared.opensMenu(of: session) { session.chrome.hold(.menu, true) }
      }
      .onReceive(center.publisher(for: NSMenu.didEndTrackingNotification)) { _ in
        session.chrome.hold(.menu, false)
      }
      .onChange(of: hasVoiceOver || hasSwitchControl, initial: true) {
        session.chrome.hold(.voiceOver, hasVoiceOver || hasSwitchControl)
      }
      .onChange(of: session.scrubbing.isActive) {
        session.chrome.hold(.scrubbing, session.scrubbing.isActive)
      }
      .onChange(of: session.isMusic, initial: true) {
        session.chrome.hold(.music, session.isMusic)
      }
      .onChange(of: session.panel) { session.chrome.show() }
  }
}

private struct SessionAlerts: ViewModifier {
  @Bindable var session: Session
  @State private var time = ""
  @State private var name = ""
  @State private var link = ""

  private var destination: TimeInterval? {
    guard let seconds = PlaybackPosition.parse(time),
      session.player.timeline?.seekableRange.contains(seconds) == true
    else { return nil }
    return seconds
  }

  func body(content: Content) -> some View {
    content
      .alert(
        session.problem?.title ?? "",
        isPresented: Binding {
          session.problem != nil
        } set: {
          if !$0 { session.problem = nil }
        }
      ) {
        Button(String(localized: .macOk)) {}
      } message: {
        Text(session.problem?.reason ?? "")
      }
      .alert(String(localized: .macCaptionLink), isPresented: $session.asksForCaptionURL) {
        TextField(String(localized: .macAddress), text: $link).autocorrectionDisabled()
        Button(String(localized: .macDownload)) {
          if let url = CaptionDownload.url(link) {
            session.downloadingCaptions = true
            Task {
              defer { session.downloadingCaptions = false }
              await session.downloadCaptions(url)
            }
          }
          link = ""
        }.keyboardShortcut(.defaultAction).disabled(CaptionDownload.url(link) == nil)
        Button(String(localized: .macCancel), role: .cancel) { link = "" }
      } message: {
        Text(.macCaptionLinkHelp)
      }
      .alert(
        String(localized: .macBookmarkName),
        isPresented: Binding {
          session.pendingMarker != nil
        } set: { shown in
          if !shown {
            session.pendingMarker = nil
            name = ""
          }
        }, presenting: session.pendingMarker
      ) { marker in
        TextField(String(localized: .macBookmarkName), text: $name)
        Button(String(localized: .macAdd)) {
          if session.canMark, session.url == marker.url {
            session.history.addMarker(name, at: marker.time, to: marker.url)
            session.panel = .chapters
          }
        }.keyboardShortcut(.defaultAction).disabled(
          name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
        Button(String(localized: .macCancel), role: .cancel) {}
      } message: { marker in
        Text(Timecode.text(marker.time))
      }
      .alert(String(localized: .macGoToTime), isPresented: $session.asksForTime) {
        TextField(
          String(localized: .macTime), text: $time,
          prompt: Text(verbatim: String(localized: .macExampleTime)))
        Button(String(localized: .macGo)) {
          if let seconds = destination { session.seek(to: seconds) }
          time = ""
        }
        .keyboardShortcut(.defaultAction)
        .disabled(destination == nil)
        Button(String(localized: .macCancel), role: .cancel) { time = "" }
      } message: {
        if let range = session.player.timeline?.seekableRange {
          Text(
            String(
              localized: .macEnterRange(
                Timecode.text(range.lowerBound), Timecode.text(range.upperBound))))
        } else {
          Text(String(localized: .macHoursMinutesAndSecondsSuchAsOr))
        }
      }
  }
}
