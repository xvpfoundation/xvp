import AppKit
import SwiftUI

/// Puts the controls over the picture. A viewer can drag them out of the way, and they stay
/// there, in this window and in the next.
struct ControllerLayer: View {
  let session: Session
  @State private var size = CGSize.zero
  /// Where the controls are while somebody drags them.
  @State private var dragged: CGPoint?
  @State private var dragStart: CGPoint?
  @State private var detents: Detents?
  @Environment(\.accessibilityReduceMotion) private var reducesMotion
  @Environment(\.layoutDirection) private var interfaceDirection
  @Environment(\.titleBarHeight) private var titleBar

  private nonisolated static var space: NamedCoordinateSpace { .named("stage") }

  var body: some View {
    let hasFailed = session.failure != nil
    GeometryReader { area in
      // Hidden controls would still draw the time ten times a second.
      if session.chrome.isVisible, !hasFailed {
        controls(in: area.size).transition(.opacity)
      }
    }
    .coordinateSpace(Self.space)
    .animation(reducesMotion ? nil : .chrome, value: session.chrome.isVisible)
    .animation(reducesMotion ? nil : .chrome, value: hasFailed)
    .animation(reducesMotion ? nil : .panel, value: session.panel == nil)
  }

  private func controls(in area: CGSize) -> some View {
    let room = room(in: area)
    // The panel stands on the controls, so they have to be at the bottom. Music has nothing
    // that they could cover.
    let isFixed =
      session.isMusic
      || session.panel != nil && !PanelLayer.fitsBesideControls(in: area.width)
    return ControllerView(
      session: session,
      width: min(ControllerView.widest, area.width - 2 * Layout.margin - panel(area))
    )
    .environment(\.layoutDirection, interfaceDirection)
    .environment(\.playerHeight, area.height)
    .onGeometryChange(for: CGRect.self) {
      $0.frame(in: Self.space)
    } action: { frame in
      size = frame.size
      session.controlsFrame = frame
    }
    .gesture(drag(in: room), isEnabled: !isFixed)
    .onChange(of: isFixed) { endDrag() }
    .pointerStyle(dragged == nil ? nil : .grabActive)
    .onHover { session.chrome.hold(.pointer, $0) }
    // Controls that go do not say that the pointer left or that a drag is over.
    .onDisappear {
      session.chrome.hold(.pointer, false)
      endDrag()
    }
    .position(isFixed ? CGPoint(x: room.midX, y: room.maxY) : position(in: room))
    .playbackCoordinates()
    .padding(.trailing, panel(area))
  }

  /// The width that the side panel takes, if there is enough for both.
  private func panel(_ area: CGSize) -> CGFloat {
    session.panel != nil && PanelLayer.fitsBesideControls(in: area.width)
      ? PanelLayer.width : 0
  }

  /// Where the middle of the controls can be.
  private func room(in area: CGSize) -> CGRect {
    let top = titleBar + Layout.margin
    let width = area.width - panel(area) - size.width - 2 * Layout.margin
    let height = area.height - size.height - top - Layout.margin
    return CGRect(
      x: Layout.margin + size.width / 2, y: top + size.height / 2, width: max(width, 0),
      height: max(height, 0))
  }

  private func position(in room: CGRect) -> CGPoint {
    if let dragged { return dragged }
    let place = session.preferences.controllerPlace
    return CGPoint(x: room.minX + room.width * place.x, y: room.minY + room.height * place.y)
  }

  private func drag(in room: CGRect) -> some Gesture {
    DragGesture(minimumDistance: 3, coordinateSpace: Self.space)
      .onChanged { value in
        let start = dragStart ?? position(in: room)
        dragStart = start
        var point = CGPoint(
          x: start.x + value.translation.width, y: start.y + value.translation.height)
        point.x = min(max(point.x, room.minX), room.maxX)
        point.y = min(max(point.y, room.minY), room.maxY)
        var detents = detents ?? Detents(scale: 1)
        let rest = detents.move(
          to: point.x, at: value.time.timeIntervalSinceReferenceDate, stops: [room.midX],
          isFree: NSEvent.isFree)
        self.detents = detents
        point.x = rest.value
        dragged = point
        if rest.arrives { Haptics.align(session.preferences) }
      }
      .onEnded { _ in
        if let dragged {
          session.preferences.controllerPlace = CGPoint(
            x: room.width > 0 ? (dragged.x - room.minX) / room.width : 0.5,
            y: room.height > 0 ? (dragged.y - room.minY) / room.height : 1)
        }
        endDrag()
      }
  }

  private func endDrag() {
    dragged = nil
    dragStart = nil
    detents = nil
  }
}
