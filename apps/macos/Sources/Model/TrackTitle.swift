import Foundation
import XVP

extension MediaTrack {
  func title(in tracks: [MediaTrack]) -> String {
    let number = (tracks.firstIndex { $0.id == id } ?? 0) + 1
    let title = menuTitle(number: number)
    guard kind == .subtitles,
      tracks.enumerated().contains(where: { index, track in
        track.id != id && track.menuTitle(number: index + 1) == title
      })
    else { return title }
    return String(localized: .macTrackNotes(title, String(localized: .macTrackNumber(number))))
  }

  private func menuTitle(number: Int) -> String {
    let title: String
    // Some Matroska files repeat the three-letter language code as the track name.
    if !language.isEmpty,
      label.isEmpty
        || (label.utf8.count <= 3 && Locale.identifier(.bcp47, from: label) == language),
      let localized = Locale.current.localizedString(forIdentifier: language)
    {
      title = localized
    } else if !label.isEmpty {
      title = label
    } else if let size {
      title = String(localized: .macTrackHeight(Int(size.height)))
    } else {
      title = String(localized: .macTrackNumber(number))
    }

    var notes: [String] = []
    if describesVideo { notes.append(String(localized: .macAudioDescription)) }
    if isMachineGenerated { notes.append(String(localized: .macGenerated)) }
    if isTranslation { notes.append(String(localized: .macTranslated)) }
    if isForced { notes.append(String(localized: .macForced)) }
    notes.removeAll { title.localizedCaseInsensitiveContains($0) }
    guard !notes.isEmpty else { return title }
    return String(
      localized: .macTrackNotes(title, notes.formatted(.list(type: .and, width: .narrow))))
  }
}
