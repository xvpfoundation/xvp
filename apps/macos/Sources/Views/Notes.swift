import SwiftUI

/// Short words in the corner about what just changed.
struct Notes: View {
  let session: Session
  @Environment(\.titleBarHeight) private var titleBar

  var body: some View {
    VStack(alignment: .leading, spacing: 8) {
      if let notice = session.notices.current {
        NoticeView(notice: notice).transition(.opacity)
      }
      if let time = session.resumedAt, session.player.status.isActive {
        ResumeNote(session: session, time: time).transition(.opacity)
      }
    }
    .padding(Layout.margin)
    .padding(.top, titleBar)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    .animation(.chrome, value: session.notices.current == nil)
    .animation(.chrome, value: session.resumedAt == nil)
  }
}

private struct NoticeView: View {
  let notice: Notice

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Label(notice.text, systemImage: notice.symbol)
        .font(.title3.weight(.medium).monospacedDigit())
        .lineLimit(2)
        .contentTransition(.identity)
      if let level = notice.level {
        Gauge(value: level) { EmptyView() }
          .gaugeStyle(.accessoryLinearCapacity).tint(.primary)
          .frame(width: 150)
      }
    }
    .padding(.horizontal, 14).padding(.vertical, 10)
    .onPane(cornerRadius: 14)
    .frame(maxWidth: 340, alignment: .leading)
    .allowsHitTesting(false)
    .accessibilityHidden(true)
    .onChange(of: notice, initial: true) {
      AccessibilityNotification.Announcement(notice.text).post()
    }
  }
}

/// Says that the film went on where the viewer left it, and offers the beginning.
private struct ResumeNote: View {
  let session: Session
  let time: TimeInterval
  @Environment(\.accessibilityVoiceOverEnabled) private var hasVoiceOver
  @Environment(\.accessibilitySwitchControlEnabled) private var hasSwitchControl

  var body: some View {
    HStack(spacing: 10) {
      Text(String(localized: .macResumedTime(Timecode.text(time)))).monospacedDigit()
      Button(String(localized: .macStartFromBeginning)) { session.startOver() }
        .buttonStyle(.borderless)
    }
    .padding(.horizontal, 14).padding(.vertical, 9)
    .fixedSize()
    .onPane(cornerRadius: 18)
    .task(id: time) {
      AccessibilityNotification.Announcement(
        String(localized: .macResumedAnnouncement(Timecode.spoken(time)))
      ).post()
      // It takes a while to reach the button without a pointer.
      if hasVoiceOver || hasSwitchControl { return }
      try? await Task.sleep(for: .seconds(6))
      if !Task.isCancelled { session.dismissResume() }
    }
  }
}
