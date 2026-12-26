#if os(tvOS)
  import SwiftUI

  /// Controls for the remote of an Apple TV: a timeline that has the focus, with the menus
  /// below it.
  struct RemoteControls: View {
    let player: Player
    @Environment(ControlsPresence.self) private var presence: ControlsPresence?
    @FocusState private var focus: Field?

    private enum Field: Hashable { case timeline, menu, skip }

    var body: some View {
      let isVisible = presence?.isVisible ?? true
      let isScrubbing = player.previewTime != nil
      VStack(spacing: 0) {
        Spacer(minLength: 0)
        let item = player.interstitial
        VStack(alignment: .leading, spacing: 18) {
          if item == nil, let title = player.info.title {
            Text(verbatim: title).font(.title3.bold()).opacity(isScrubbing ? 0 : 1)
          }
          HStack {
            // The same button for a break and for the stream. If it went away with the focus,
            // nothing would have it, and the remote could do nothing any more.
            TransportButton(player: player, item: item, hasFocus: focus == .timeline)
              .focused($focus, equals: .timeline)
            if let item {
              Spacer()
              SkipInterstitialButton(player: player, item: item)
                .focused($focus, equals: .skip)
            }
          }
          if let item {
            InterstitialRail(item: item)
          } else {
            HStack {
              SettingsMenu(player: player).focused($focus, equals: .menu)
              PictureInPictureButton(window: player.pictureInPicture)
            }
            .labelStyle(.iconOnly)
            // A finger that slips down should not lose the place that it looks for.
            .disabled(isScrubbing)
          }
        }
        .modifier(BottomControls())
        .padding(.horizontal, 80).padding(.vertical, 54)
        .background {
          LinearGradient(
            colors: [.clear, .black.opacity(0.75)], startPoint: .top, endPoint: .bottom)
        }
      }
      .overlay { WaitingIndicator(player: player) }
      .environment(\.colorScheme, .dark)
      .defaultFocus($focus, .timeline)
      .onChange(of: isVisible) { if isVisible { focus = .timeline } }
      .onChange(of: player.interstitial == nil) { if isVisible { focus = .timeline } }
      // The next ad may not have the button that has the focus.
      .onChange(of: player.interstitial?.offersSkip == true) { _, offers in
        if isVisible, !offers { focus = .timeline }
      }
      // A press on Select should do what the viewer chose, however long that takes.
      .onChange(of: focus) { presence?.isHeld = focus == .menu || focus == .skip }
    }
  }

  extension XVPRemoteScan {
    /// Several presses in a row go further each time. While the player plays, it goes there.
    /// While it is paused, the viewer looks for a place, and sees pictures of it first.
    @MainActor mutating func move(_ press: MoveCommandDirection, _ player: Player) {
      let direction: Direction
      switch press {
      case .left: direction = .backward
      case .right: direction = .forward
      default: return
      }
      guard player.interstitial == nil, let range = player.timeline?.seekableRange,
        let target = move(
          direction, from: player.previewTime ?? player.currentTime, in: range,
          paused: !player.isPlaying)
      else { return }
      if player.isPlaying, player.previewTime == nil {
        player.seek(to: target)
      } else {
        player.previewTime = target
      }
    }

    /// The same with a finger. A film that plays stays where it is, because a hand on the
    /// remote touches it easily.
    @MainActor static func swipe(_ points: CGFloat, speed: CGFloat, _ player: Player) {
      guard player.interstitial == nil, let range = player.timeline?.seekableRange,
        !player.isPlaying || player.previewTime != nil
      else { return }
      let target =
        (player.previewTime ?? player.currentTime)
        + way(points, speed: speed, length: range.upperBound - range.lowerBound)
      player.previewTime = min(max(target, range.lowerBound), range.upperBound)
    }

    /// How many seconds a finger goes. A fast one gets through all of a film at once, and a slow
    /// one goes a tenth as far, to find a scene.
    static func way(_ points: CGFloat, speed: CGFloat, length: TimeInterval) -> TimeInterval {
      length * Double(points / 1_920 * min(max(speed / 4_000, 0.1), 1))
    }
  }

  extension Player {
    /// Select and Play/Pause: go on from the place that the viewer found.
    func pressPlay() {
      guard let previewTime else { return togglePlayback() }
      self.previewTime = nil
      seek(to: previewTime)
      play()
    }
  }

  /// Plays and pauses, and shows where the viewer is: on the timeline, or in a break. Left and
  /// right go somewhere else.
  struct TransportButton: View {
    let player: Player
    /// The ad that runs, if this shows one.
    let item: Interstitial?
    let hasFocus: Bool
    @State private var scan = XVPRemoteScan()
    @Environment(ControlsPresence.self) private var presence: ControlsPresence?
    @Environment(\.locale) private var locale

    var body: some View {
      let labels = ControlLabels(locale)
      let isScrubbing = player.previewTime != nil
      let isTimeline = hasFocus && item == nil
      Button {
        player.pressPlay()
      } label: {
        if let item {
          BreakLabel(player: player, item: item, hasFocus: hasFocus)
        } else {
          TimelineLabel(player: player, hasFocus: hasFocus)
        }
      }
      .buttonStyle(PlainFocusStyle())
      .onRemote(isActive: isTimeline) {
        scan.move($0, player)
        presence?.show()
      } swipe: {
        XVPRemoteScan.swipe($0, speed: $1, player)
        presence?.show()
      }
      // Back goes back to where the film stands.
      .onExitCommand(perform: isScrubbing ? { player.previewTime = nil } : nil)
      .onChange(of: isScrubbing) { presence?.isScrubbing = isScrubbing }
      .onChange(of: isTimeline) { if !isTimeline { player.previewTime = nil } }
      .onDisappear {
        player.previewTime = nil
        presence?.isScrubbing = false
      }
      .accessibilityIdentifier("xvp.timeline")
      .accessibilityLabel(
        labels.transport(playing: player.isPlaying, ended: player.status == .ended)
      )
      .accessibilityValue(spoken(labels))
    }

    private func spoken(_ labels: ControlLabels) -> String {
      if let item {
        let ad = MenuLabels(locale).ad(item.index, of: item.count)
        guard let duration = item.duration else { return ad }
        let left = Stamp.text((duration - item.clock.time).rounded(.up), locale: locale)
        return "\(ad), \(left)"
      }
      guard let range = player.timeline?.seekableRange else { return "" }
      return labels.position(
        Stamp.text((player.previewTime ?? player.clock.time) - range.lowerBound, locale: locale),
        Stamp.text(range.upperBound - range.lowerBound, locale: locale))
    }
  }

  private struct TimelineLabel: View {
    let player: Player
    let hasFocus: Bool
    @Environment(\.locale) private var locale
    @State private var width: CGFloat = 1

    var body: some View {
      VStack(spacing: 10) {
        let range = player.timeline?.seekableRange ?? 0...1
        let position = player.previewTime ?? player.clock.time
        Rail(
          range: range, position: position, loaded: player.bufferedRanges,
          chapters: player.info.chapters, isExpanded: hasFocus
        )
        .onGeometryChange(for: CGFloat.self) {
          $0.size.width
        } action: {
          width = $0
        }
        .overlay(alignment: .bottomLeading) {
          if let time = player.previewTime {
            let share = (time - range.lowerBound) / max(range.upperBound - range.lowerBound, 1)
            PreviewLabel(
              image: player.previewImage, chapter: player.info.chapter(at: time)?.title ?? "",
              text: Stamp.text(time - range.lowerBound, locale: locale)
            )
            .above(width * min(max(share, 0), 1), of: width)
          }
        }
        HStack {
          Image(systemName: player.isPlaying ? "play.fill" : "pause.fill")
          Text(verbatim: Stamp.text(position - range.lowerBound, locale: locale))
          Spacer()
          if player.isLive {
            Text(verbatim: ControlLabels(locale).live).bold()
          } else if player.timeline != nil {
            Text(verbatim: "−" + Stamp.text(range.upperBound - position, locale: locale))
          }
        }
        .font(.callout.monospacedDigit())
      }
      .contentShape(.rect)
      // Time runs from left to right in every language.
      .environment(\.layoutDirection, .leftToRight)
    }
  }

  private struct BreakLabel: View {
    let player: Player
    let item: Interstitial
    let hasFocus: Bool

    var body: some View {
      HStack {
        Image(systemName: player.isPlaying ? "play.fill" : "pause.fill")
        InterstitialText(item: item)
      }
      .padding(.horizontal, 32).padding(.vertical, 16)
      .foregroundStyle(hasFocus ? .black : .white)
      .background(.white.opacity(hasFocus ? 1 : 0.2), in: .capsule)
    }
  }

  /// The labels show the focus themselves.
  struct PlainFocusStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View { configuration.label }
  }
#endif
