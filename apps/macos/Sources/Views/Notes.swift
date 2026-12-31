import SwiftUI

/// Short words in the corner about what just changed.
struct Notes: View {
  let session: Session
  @Environment(\.accessibilityReduceMotion) private var still
  @Environment(\.titleBarHeight) private var titleBar

  var body: some View {
    GeometryReader { area in
      let room = space(in: area.size)
      HStack(alignment: .top, spacing: 0) {
        VStack(alignment: .leading, spacing: 8) {
          if let notice = session.notices.current {
            NoticeView(notice: notice)
              .transaction(value: session.player.volume) { $0.disablesAnimations = true }
              .transition(.opacity)
          }
          if let time = session.resumedAt, session.player.status.isActive {
            ResumeNote(session: session, time: time).transition(.opacity)
          }
          if session.showsStatistics, !session.isMusic, !session.player.pictureInPicture.isActive,
            room.height >= 24, room.width >= 100
          {
            PlaybackReadout(session: session)
          }
        }
        Spacer(minLength: 0)
        if !session.player.pictureInPicture.isActive {
          UpNext(session: session).layoutPriority(1)
        }
      }
      .frame(width: room.width, height: room.height, alignment: .topLeading)
      .padding(.leading, room.minX).padding(.top, room.minY)
    }
    .animation(still ? nil : .chrome, value: session.notices.current == nil)
    .animation(still ? nil : .chrome, value: session.resumedAt == nil)
  }

  /// Keep two lines clear in each selected language, including after the controls move.
  private func space(in area: CGSize) -> CGRect {
    let margin = Layout.margin
    let vertical = area.height < 240 ? 4 : margin
    let look = session.preferences.subtitles
    let lines = look.letterSize(for: session.pictureSize, in: area) * 2.6
    let captions = session.player.selectedSubtitleTrack != nil
    let secondary = session.player.secondarySubtitleTrack != nil
    var top = max(titleBar + vertical, secondary ? lines + 24 : 0)
    var bottom =
      area.height - (captions ? max(16, area.height * look.height) + lines + 6 : vertical)
    if session.chrome.isVisible, let controls = session.controlsFrame {
      let above = controls.minY - (captions && controls.maxY >= bottom ? lines + 16 : 6)
      let below = controls.maxY + 6
      if above - top >= 90 || above - top >= bottom - below {
        bottom = min(bottom, above)
      } else {
        top = max(top, below)
      }
    }
    let covered = session.panel == nil ? 0 : PanelLayer.width
    return CGRect(
      x: margin, y: top, width: max(0, area.width - 2 * margin - covered),
      height: max(0, bottom - top))
  }
}

private struct NoticeView: View {
  let notice: Notice
  @Environment(\.accessibilityReduceMotion) private var still

  var body: some View {
    VStack(alignment: .leading, spacing: 6) {
      Label {
        Text(notice.text)
      } icon: {
        Image(systemName: notice.symbol, variableValue: notice.level)
          .transaction { if still { $0.disablesAnimations = true } }
      }
      .contentTransition(.identity)
      .font(.title3.weight(.medium).monospacedDigit())
      .lineLimit(2)
      if let level = notice.level {
        Gauge(value: level) { EmptyView() }
          .gaugeStyle(.accessoryLinearCapacity).tint(.primary)
          // The accessory gauge animates internally even when the transaction disables it.
          .id(level)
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
    let start = Button(String(localized: .macStartFromBeginning)) { session.startOver() }
      .buttonStyle(.borderless)
    ViewThatFits {
      HStack(spacing: 10) {
        Text(String(localized: .macResumedTime(Timecode.text(time)))).monospacedDigit()
        start
      }
      .padding(.horizontal, 14).padding(.vertical, 9)
      .onPane(cornerRadius: 18)
      start.padding(.horizontal, 10).padding(.vertical, 4).onPane(cornerRadius: 12)
      Color.clear.frame(width: 0, height: 0)
    }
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
