import Foundation
import XVP

extension MediaTrack {
  func title(in tracks: [MediaTrack]) -> String {
    let title: String
    if !label.isEmpty {
      title = label
    } else if !language.isEmpty,
      let localized = Locale.current.localizedString(forIdentifier: language)
    {
      title = localized
    } else if let size {
      title = String(localized: .macTrackHeight(Int(size.height)))
    } else {
      title = String(localized: .macTrackNumber((tracks.firstIndex { $0.id == id } ?? 0) + 1))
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
