import SwiftUI
import XVP

/// Says what the film in front is made of, and how it plays.
struct InspectorView: View {
  var body: some View {
    let session = Windows.shared.front
    Group {
      if let session, session.url != nil {
        ScrollView {
          VStack(alignment: .leading, spacing: 0) {
            FileFacts(session: session)
            if let track = session.player.currentVideoTrack {
              FactSection(title: String(localized: .macVideo), key: "video") {
                PictureFacts(track: track, size: session.player.pictureSize)
              }
            }
            if let track = session.player.selectedAudioTrack {
              FactSection(title: String(localized: .macAudio), key: "audio") {
                SoundFacts(track: track)
              }
            }
            PlaybackFacts(session: session).id(ObjectIdentifier(session))
          }
          .padding(.vertical, 6)
        }
        .scrollBounceBehavior(.basedOnSize)
      } else {
        PanePlaceholder(title: .macNoMediaOpen, symbol: "info.circle", detail: .macInspectHint) {
          EmptyView()
        }
      }
    }
    .font(.subheadline)
    .frame(minWidth: 310, idealWidth: 360, minHeight: 260, idealHeight: 480)
  }
}

/// A part that closes, and stays closed the next time.
private struct FactSection<Content: View>: View {
  let title: String
  private let isLast: Bool
  @AppStorage private var isOpen: Bool
  private let content: Content

  init(
    title: String, key: String, isLast: Bool = false, @ViewBuilder content: () -> Content
  ) {
    self.title = title
    self.isLast = isLast
    _isOpen = AppStorage(wrappedValue: true, "inspector." + key)
    self.content = content()
  }

  var body: some View {
    DisclosureGroup(isExpanded: $isOpen) {
      Grid(alignment: .leadingFirstTextBaseline, horizontalSpacing: 8, verticalSpacing: 5) {
        content
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.top, 4).padding(.bottom, 6)
    } label: {
      Text(title).fontWeight(.semibold).lineLimit(1).truncationMode(.middle)
    }
    .padding(.horizontal, 12).padding(.vertical, 5)
    if !isLast { Divider().padding(.horizontal, 12) }
  }
}

private struct Fact: View {
  let name: String
  let value: String?

  init(_ name: String, _ value: String?) {
    self.name = name
    self.value = value
  }

  var body: some View {
    if let value, !value.isEmpty {
      GridRow {
        Text(name).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
          .multilineTextAlignment(.trailing).frame(maxWidth: 112, alignment: .trailing)
        Text(value).monospacedDigit().textSelection(.enabled)
          .fixedSize(horizontal: false, vertical: true)
      }
      .accessibilityElement(children: .combine)
    }
  }
}

private struct FileFacts: View {
  let session: Session
  @State private var size: String?

  var body: some View {
    let player = session.player
    let tags = player.info.tags
    FactSection(
      title: session.title, key: "file"
    ) {
      Fact(String(localized: .macKind), kind)
      Fact(
        String(localized: .macLength),
        player.duration.map { Timecode.text($0) }
          ?? (player.isLive ? String(localized: .macLive) : nil))
      Fact(String(localized: .macSize), size)
      if !session.isPrivate {
        Fact(
          String(localized: .macTitle), player.info.title == session.title ? nil : player.info.title
        )
        Fact(String(localized: .macArtist), tags["artist"])
        Fact(String(localized: .macAlbum), tags["album"])
      }
      Fact(
        String(localized: .macChapters),
        session.chapters.isEmpty ? nil : "\(session.chapters.count)")
      if !session.isPrivate { Fact(String(localized: .macWhere), place) }
    }
    .task(id: session.url) {
      size = nil
      guard let url = session.url, url.isFileURL else { return }
      let bytes = await MediaFiles.size(of: url)
      size = bytes.map { $0.formatted(.byteCount(style: .file)) }
    }
  }

  private var kind: String? {
    guard let url = session.url else { return nil }
    return url.pathExtension.isEmpty ? nil : url.pathExtension.uppercased()
  }

  private var place: String? {
    guard let url = session.url else { return nil }
    guard url.isFileURL else { return url.host() }
    let folder = url.deletingLastPathComponent().path(percentEncoded: false)
    return (folder as NSString).abbreviatingWithTildeInPath
  }
}

private struct PictureFacts: View {
  let track: MediaTrack
  /// Of the picture that shows, for a track that does not say its own.
  let size: CGSize?

  var body: some View {
    Fact(String(localized: .macFormat), track.codecName)
    Fact(
      String(localized: .macPixels),
      (track.size ?? size).map { "\(Int($0.width)) × \(Int($0.height))" })
    Fact(
      String(localized: .macFrameRate),
      track.frameRate.map {
        $0.formatted(.number.precision(.fractionLength(0...3)))
          + String(localized: .macFramesPerSecond)
      })
    Fact(String(localized: .macRange), range)
    Fact(String(localized: .macDataRate), Amount.rate(track.bitrate))
  }

  private var range: String? {
    switch track.dynamicRange {
    case .standard: String(localized: .macSdr)
    case .hlg: String(localized: .macHdrHlg)
    case .pq: String(localized: .macHdrPq)
    case nil: nil
    }
  }
}

private struct SoundFacts: View {
  let track: MediaTrack

  var body: some View {
    Fact(String(localized: .macFormat), track.codecName)
    Fact(String(localized: .macChannels), ChannelName.of(track.channels))
    Fact(String(localized: .macDataRate), Amount.rate(track.bitrate))
    Fact(String(localized: .macLanguage), language)
  }

  private var language: String? {
    // “und” says that nobody wrote it down, and “zxx” that nobody speaks.
    guard !["", "und", "zxx"].contains(track.language) else { return nil }
    return Locale.current.localizedString(forIdentifier: track.language) ?? track.language
  }
}

/// Numbers that change while the film plays.
private struct PlaybackFacts: View {
  let session: Session
  private var player: Player { session.player }

  var body: some View {
    FactSection(title: String(localized: .macPlayback), key: "playback", isLast: true) {
      Fact(String(localized: .macPlayedBy), route)
        .onAppear { session.monitor.show(session, graphs: true) }
        .onDisappear { session.monitor.hide(graphs: true) }
      if let numbers = session.monitor.numbers {
        if numbers.frames > 0 {
          Fact(String(localized: .macFrames), numbers.frames.formatted())
          Fact(String(localized: .macDropped), numbers.droppedFrames.formatted())
        }
        Fact(
          String(localized: .macLoadedAhead),
          numbers.bufferedAhead.formatted(.number.precision(.fractionLength(0)))
            + String(localized: .macSecondsUnit))
        if numbers.bytesInMemory > 0 {
          Fact(
            String(localized: .macInMemory),
            Int64(numbers.bytesInMemory).formatted(.byteCount(style: .memory)))
        }
        if !session.isFile {
          Fact(String(localized: .macNetwork), Amount.rate(numbers.networkSpeed))
          let history = session.monitor.history.samples
          Text(.macLastMinute).font(.caption).foregroundStyle(.secondary)
          Trace(name: .macNetwork, values: history.map(\.speed))
          Trace(name: .macDataRate, values: history.map(\.bitrate))
          Trace(name: .macLoadedAhead, values: history.map(\.buffered), seconds: true)
        }
        if numbers.stalls > 0 { Fact(String(localized: .macWaits), numbers.stalls.formatted()) }
      }
    }
  }

  private var route: String? {
    switch player.activeRoute {
    case .engine: String(localized: .macXvpEngine)
    case .reader: String(localized: .macXvpReader)
    case .system: String(localized: .macAvplayer)
    case nil: nil
    }
  }
}

private enum Amount {
  /// Of bits in a second.
  static func rate(_ bits: Int?) -> String? { rate(bits.map(Double.init)) }

  static func rate(_ bits: Double?) -> String? {
    guard let bits, bits > 0 else { return nil }
    return bits < 1_000_000
      ? (bits / 1000).formatted(.number.precision(.fractionLength(0)))
        + String(localized: .macKilobitsPerSecond)
      : (bits / 1_000_000).formatted(.number.precision(.fractionLength(1)))
        + String(localized: .macMegabitsPerSecond)
  }
}

struct Trace: View {
  let name: LocalizedStringResource
  let values: [Double?]
  var seconds = false
  @Environment(\.colorSchemeContrast) private var contrast

  var body: some View {
    if let peak = values.compactMap(\.self).max() {
      let value =
        seconds
        ? Timecode.spoken(peak) : Amount.rate(peak) ?? "–"
      let description = String(localized: .macPeak(value))
      GridRow(alignment: .center) {
        VStack(alignment: .trailing, spacing: 2) {
          Text(name)
          Text(value).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
        }
        .multilineTextAlignment(.trailing)
        .fixedSize(horizontal: false, vertical: true)
        .frame(maxWidth: 112, alignment: .trailing)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(Text(name))
        .accessibilityValue(description)
        Canvas { context, size in
          let ink = GraphicsContext.Shading.color(contrast == .increased ? .primary : .accentColor)
          var path = Path()
          var connected = false
          for (i, sample) in values.enumerated() {
            guard let sample else {
              connected = false
              continue
            }
            let point = CGPoint(
              x: size.width * Double(NetworkHistory.limit - values.count + i)
                / Double(NetworkHistory.limit - 1),
              y: size.height * (1 - sample / max(1, peak)))
            if connected {
              path.addLine(to: point)
            } else {
              path.move(to: point)
              context.fill(
                Path(ellipseIn: CGRect(x: point.x - 1.5, y: point.y - 1.5, width: 3, height: 3)),
                with: ink)
            }
            connected = true
          }
          context.stroke(path, with: ink, lineWidth: contrast == .increased ? 2 : 1.5)
        }
        .padding(3).frame(height: 36)
        .background(.quaternary, in: .rect(cornerRadius: 5))
        .help(description)
        .accessibilityHidden(true)
      }
    }
  }
}

struct PlaybackReadout: View {
  let session: Session

  var body: some View {
    ViewThatFits {
      VStack(alignment: .leading, spacing: 3) {
        picture
        decoding
      }
      .padding(10).onPane(cornerRadius: 12)
      HStack(spacing: 16) {
        VStack(alignment: .leading, spacing: 1) { picture }
        VStack(alignment: .leading, spacing: 1) { decoding }
      }
      .padding(.horizontal, 10).padding(.vertical, 4).onPane(cornerRadius: 10)
      HStack(spacing: 10) {
        picture
        decoding
      }
      .padding(.horizontal, 8).padding(.vertical, 4).onPane(cornerRadius: 10)
      Color.clear.frame(width: 0, height: 0)
    }
    .font(.caption.monospacedDigit())
    .allowsHitTesting(false)
    .accessibilityElement(children: .combine)
    .onAppear { session.monitor.show(session) }
    .onDisappear { session.monitor.hide() }
  }

  @ViewBuilder private var picture: some View {
    let player = session.player
    if let size = player.pictureSize {
      Text(
        .macPixelDimensions(
          Int(size.width).formatted(.number.grouping(.never)),
          Int(size.height).formatted(.number.grouping(.never))))
    }
    if let rate = Amount.rate(player.currentVideoTrack?.bitrate) { Text(rate) }
  }

  @ViewBuilder private var decoding: some View {
    if let numbers = session.monitor.numbers {
      if let decoder = numbers.videoDecoder {
        Text(decoder == .hardware ? .macHardware : .macSoftware)
      }
      Text(.macDroppedCount(numbers.droppedFrames.formatted()))
    }
  }
}
