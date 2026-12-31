import SwiftUI
import XVP

struct CueSearch: View {
  let session: Session
  let cues: [XVPCue]
  let reader: ScrollViewProxy
  @FocusState private var focused: Bool
  @State private var query = ""
  @State private var matches: [Int] = []
  @State private var searched = false
  private struct Search: Equatable {
    let term: String
    let count: Int
  }
  @State private var previous: (time: Double, playing: Bool)?

  var body: some View {
    PanelSection(title: String(localized: .macFindALine)) {
      TextField(
        session.player.searchableCues.isEmpty
          ? String(localized: .macEmbeddedLines) : String(localized: .macSearchTheseSubtitles),
        text: $query
      )
      .textFieldStyle(.roundedBorder)
      .focused($focused)
      .id("findLine")
      .onChange(of: session.wantsLineSearch, initial: true) {
        if session.wantsLineSearch {
          reader.scrollTo("findLine", anchor: .center)
          focused = true
          session.wantsLineSearch = false
        }
      }
      .onExitCommand { focused = false }
      .task(id: Search(term: query, count: cues.count)) {
        searched = false
        matches = []
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !term.isEmpty else { return }
        try? await Task.sleep(for: .milliseconds(130))
        guard !Task.isCancelled else { return }
        let results = await Self.search(term, cues)
        if !Task.isCancelled {
          matches = results
          searched = true
        }
      }
      if searched && matches.isEmpty {
        Label(String(localized: .macNoLines), systemImage: "magnifyingglass").foregroundStyle(
          .secondary)
      }
      if session.player.repeatedSection != nil {
        Button(String(localized: .macClearLoop)) { session.player.repeatedSection = nil }
      }
      if let previous {
        Button(String(localized: .macBackToPreviousPosition), systemImage: "arrow.uturn.backward") {
          session.player.repeatedSection = nil
          session.seek(to: previous.time)
          if previous.playing { session.player.play() } else { session.player.pause() }
          self.previous = nil
        }
      }
      ForEach(matches, id: \.self) { i in
        if cues.indices.contains(i) {
          let cue = cues[i]
          let start = max(0, cue.start + session.player.subtitleDelay)
          HStack {
            Button {
              play(cue, repeating: false)
            } label: {
              HStack(alignment: .firstTextBaseline) {
                Text(Timecode.text(start)).monospacedDigit().foregroundStyle(.brand).fixedSize()
                Text(cue.text).lineLimit(3).multilineTextAlignment(.leading)
                Spacer(minLength: 0)
              }.contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(cue.text)
            .accessibilityValue(Timecode.spoken(start))
            Menu {
              Button(String(localized: .macReplayLine), systemImage: "arrow.counterclockwise") {
                play(cue, repeating: false)
              }
              Button(String(localized: .macLoopLine), systemImage: "repeat") {
                play(cue, repeating: true)
              }.disabled(!session.canRepeatItem)
              Button(String(localized: .macAlignLine), systemImage: "clock") {
                session.setDelay(session.player.currentTime - cue.start)
              }
            } label: {
              Label(String(localized: .macMore), systemImage: "ellipsis.circle")
            }.menuStyle(.button).labelStyle(.iconOnly).buttonStyle(.borderless).menuIndicator(
              .hidden)
          }
          .accessibilityElement(children: .contain)
        }
      }
      if matches.count == 40 {
        Text(String(localized: .macShowingTheFirstMatches)).foregroundStyle(.secondary)
      }
    }
  }

  private func play(_ cue: XVPCue, repeating: Bool) {
    if previous == nil { previous = (session.player.currentTime, session.isPlaying) }
    session.playLine(cue, repeating: repeating)
  }

  @concurrent static func search(_ term: String, _ cues: [XVPCue]) async -> [Int] {
    var hits: [Int] = []
    for i in cues.indices {
      if Task.isCancelled || hits.count == 40 { break }
      if cues[i].text.localizedStandardContains(term) { hits.append(i) }
    }
    return hits
  }
}

struct UpNext: View {
  let session: Session

  var body: some View {
    let queue = session.queue
    let player = session.player
    if !session.isPrivate, !session.isMusic, !session.skipNextAdvance,
      session.preferences.showsUpNext, queue.advancesAutomatically, queue.hasNext,
      queue.repetition != .one, session.isPlaying, !player.isLive, player.repeatedSection == nil,
      let index = queue.currentIndex, queue.items.count > 1, let length = player.duration,
      length > 25, (0...8).contains(length - player.clock.time)
    {
      let next = queue.items[(index + 1) % queue.items.count]
      let title = next.nowPlaying?.title ?? next.source.url?.lastPathComponent ?? ""
      let actions = HStack {
        Button(String(localized: .macPlayNext)) { session.playNext() }
          .accessibilityHint(title)
        Button(String(localized: .macStopAfterThisVideo)) { session.skipNextAdvance = true }
      }
      ViewThatFits {
        VStack(alignment: .leading, spacing: 7) {
          Text(String(localized: .macUpNext)).font(.caption.bold()).foregroundStyle(.secondary)
          Text(title).lineLimit(1).truncationMode(.middle)
          actions
        }
        .padding(14).onPane(cornerRadius: 24).frame(maxWidth: 310)
        actions.controlSize(.small).padding(.horizontal, 8).padding(.vertical, 3)
          .onPane(cornerRadius: 14).help(title)
        Color.clear.frame(width: 0, height: 0)
      }
    }
  }
}
