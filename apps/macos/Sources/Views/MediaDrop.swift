import SwiftUI
import XVP

enum DropKind: Equatable {
  case media, captions, pair, unsupported

  static func intent(_ urls: [URL]) -> Self {
    guard !urls.isEmpty,
      urls.allSatisfy({ url in
        MediaAddress.accepts(url)
          && (!url.isFileURL || MediaLibrary.kind(of: url) != nil
            || SavedPlayback.recognizes(url)
            || ["m3u8", "mpd"].contains(url.pathExtension.lowercased()) || MediaFiles.isFolder(url))
      })
    else { return .unsupported }
    if urls.contains(where: SavedPlayback.recognizes),
      urls.filter({ !MediaFiles.isSubtitles($0) }).count > 1
    {
      return .unsupported
    }
    let count = urls.filter { MediaFiles.isSubtitles($0) }.count
    if count == 0 { return .media }
    return count == urls.count ? .captions : .pair
  }
}

struct MediaDrop: ViewModifier {
  let session: Session?
  @State private var intent: DropKind?
  @State private var rejected = false
  @Environment(\.accessibilityReduceMotion) private var still

  func body(content: Content) -> some View {
    content
      .overlay {
        if let intent {
          DropGuide(intent: intent, hasFilm: session != nil)
            .transition(still ? .opacity : .scale(scale: 0.97).combined(with: .opacity))
        }
      }
      .animation(still ? nil : .spring(duration: 0.32, bounce: 0.14), value: intent)
      .alert(String(localized: .macDropError), isPresented: $rejected) {
      } message: {
        Text(.macUnplayableDrop)
      }
      .dropDestination(for: URL.self) { urls, _ in
        intent = nil
        guard DropKind.intent(urls) != .unsupported else {
          rejected = true
          return false
        }
        Windows.shared.open(
          urls, in: session, privately: session?.isPrivate ?? Windows.shared.privateWelcome)
        return true
      } isTargeted: { hovering in
        guard hovering else {
          intent = nil
          return
        }
        let board = NSPasteboard(name: .drag)
        let urls = board.readObjects(forClasses: [NSURL.self], options: nil) as? [URL] ?? []
        intent = urls.isEmpty ? .media : DropKind.intent(urls)
      }
  }
}

struct DropGuide: View {
  let intent: DropKind
  let hasFilm: Bool
  @State private var entered = false
  @Environment(\.accessibilityReduceMotion) private var still
  @Environment(\.accessibilityReduceTransparency) private var solid
  @Environment(\.colorSchemeContrast) private var contrast

  var prompt: String {
    switch intent {
    case .unsupported: String(localized: .macDropError)
    case .media: String(localized: .macDropToOpen)
    case .captions:
      hasFilm
        ? String(localized: .macDropToAddSubtitles) : String(localized: .macDropThenChooseAVideo)
    case .pair: String(localized: .macOpenWithSubtitles)
    }
  }

  var body: some View {
    ZStack {
      Color.black.opacity(solid || contrast == .increased ? 1 : 0.52)
      if #available(macOS 26, *) {
        outline(ConcentricRectangle(corners: .concentric(minimum: .fixed(6))))
      } else {
        outline(RoundedRectangle(cornerRadius: 8))
      }
      promptView
    }
    .environment(\.colorScheme, .dark)
    .tint(.brand)
    .allowsHitTesting(false)
    .accessibilityElement(children: .ignore)
    .accessibilityLabel(prompt)
    .onAppear {
      entered = true
      AccessibilityNotification.Announcement(prompt).post()
    }
  }

  private func outline(_ shape: some Shape) -> some View {
    shape
      .fill(.brand.opacity(0.08))
      .overlay {
        shape.stroke(
          .tint,
          style: StrokeStyle(
            lineWidth: contrast == .increased ? 4 : 2,
            lineCap: .round, dash: [8, 7], dashPhase: entered ? 0 : 30)
        )
        .animation(still ? nil : .easeOut(duration: 0.54), value: entered)
      }
      .padding(9)
  }

  private var promptView: some View {
    VStack(spacing: 13) {
      Image(
        systemName: intent == .unsupported
          ? "exclamationmark.triangle"
          : intent == .media ? "play.rectangle.on.rectangle.fill" : "captions.bubble.fill"
      )
      .font(.system(size: 38, weight: .medium)).foregroundStyle(.tint)
      .scaleEffect(still || entered ? 1 : 0.66)
      .offset(y: still || entered ? 0 : -14)
      .animation(still ? nil : .spring(duration: 0.47, bounce: 0.32), value: entered)
      Text(prompt).font(.title3.bold())
    }
    .padding(.horizontal, 32).padding(.vertical, 24)
    .onPane(cornerRadius: 24)
  }
}
