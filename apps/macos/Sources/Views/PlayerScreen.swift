import AVFoundation
import SwiftUI
import Translation
import XVP

/// Everything in the window of a film.
struct PlayerScreen: View {
  let session: Session
  @State private var isTargeted = false
  @State private var titleBar: CGFloat = 0

  var body: some View {
    ZStack {
      PictureArea(session: session)
      if session.isMusic { MusicView(session: session) }
      Stage(session: session)
      TitleBackground(chrome: session.chrome)
      if let failure = session.failure { FailureView(session: session, error: failure) }
      WaitingView(player: session.player)
      GlassGroup {
        ZStack {
          ControllerLayer(session: session)
          Notes(session: session)
        }
      }
    }
    .overlay(alignment: .trailing) { PanelLayer(session: session) }
    .overlay { if isTargeted { DropFrame().background(.black.opacity(0.5)) } }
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
    .dropDestination(for: URL.self) { urls, _ in
      let urls = urls.filter { MediaAddress.accepts($0) }
      if !urls.isEmpty { Windows.shared.open(urls, in: session) }
      return !urls.isEmpty
    } isTargeted: {
      isTargeted = $0
    }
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
      .overlay(alignment: .bottom) {
        SubtitleTranslation(session: session)
          .padding(.bottom, inset + letters * 1.5).padding(.trailing, covered)
      }
  }

  /// The panel would hide the end of a line.
  private var covered: CGFloat {
    session.panel != nil && PanelLayer.fitsBesideControls(in: size.width) ? PanelLayer.width : 0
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

  var body: some View {
    // The title of a window behind others is dim, so the bar alone is too bright over snow.
    Rectangle().fill(.bar).background(.black.opacity(0.35))
      .frame(height: height)
      .frame(maxHeight: .infinity, alignment: .top)
      .opacity(chrome.isVisible ? 1 : 0)
      .animation(.chrome, value: chrome.isVisible)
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
        ProgressView { if isReconnecting { Text("Reconnecting…") } }
          .controlSize(.large).padding(14).onPane(cornerRadius: 30)
          .accessibilityElement(children: .ignore)
          .accessibilityLabel(isReconnecting ? "Reconnecting" : "Loading")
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
      if !isReconnecting { AccessibilityNotification.Announcement("Loading").post() }
    }
    .onChange(of: isReconnecting) {
      if isReconnecting { AccessibilityNotification.Announcement("Reconnecting").post() }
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
      Label("Cannot play “\(session.title)”", systemImage: "play.slash")
    } description: {
      Text(error.localizedDescription)
    } actions: {
      Button("Try Again") { session.tryAgain() }.buttonStyle(.borderedProminent)
        // The system takes the mint away from a window that is not in front.
        .foregroundStyle(isActive ? AnyShapeStyle(.black) : AnyShapeStyle(.primary))
      if session.queue.hasNext { Button("Play Next") { session.playNext() } }
      Button("Open Another File…") { Task { await Windows.shared.pickFiles() } }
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
        Button("OK") {}
      } message: {
        Text(session.problem?.reason ?? "")
      }
      .alert("Go to Time", isPresented: $session.asksForTime) {
        TextField("Time", text: $time, prompt: Text(verbatim: "1:23:45"))
        Button("Go") {
          if let seconds = PlaybackPosition.parse(time) { session.seek(to: seconds) }
          time = ""
        }
        .keyboardShortcut(.defaultAction)
        .disabled(PlaybackPosition.parse(time) == nil)
        Button("Cancel", role: .cancel) { time = "" }
      } message: {
        Text("Hours, minutes and seconds, such as 1:23:45 or 12:30.")
      }
  }
}
