import SwiftUI
import VisionKit

struct SettingsView: View {
  var body: some View {
    TabView {
      Tab(String(localized: .macGeneral), systemImage: "gearshape") {
        GeneralSettings(preferences: .shared)
      }
      Tab(String(localized: .macPlayback), systemImage: "play.circle") {
        PlaybackSettings(preferences: .shared)
      }
      Tab(String(localized: .macSubtitles), systemImage: "captions.bubble") {
        SubtitleSettings(preferences: .shared)
      }
      Tab(String(localized: .macControls), systemImage: "hand.tap") {
        ControlSettings(preferences: .shared)
      }
      Tab(String(localized: .macKeyAssignments), systemImage: "keyboard") {
        ShortcutSettings(preferences: .shared)
      }
    }
    .formStyle(.grouped)
    .frame(minWidth: 480, idealWidth: 540, maxWidth: 680)
    .frame(minHeight: 420, idealHeight: 510, maxHeight: 610)
  }
}

private struct GeneralSettings: View {
  @State private var choosesFormats = false
  @State private var confirmsClear = false
  @AppStorage("showMenuBarPlayer") private var showMenuBarPlayer = false
  @Bindable var preferences: Preferences

  var body: some View {
    Form {
      Section {
        LabeledContent {
          Button {
            choosesFormats = true
          } label: {
            Text(.macChooseFormats)
          }
          .sheet(isPresented: $choosesFormats) { DefaultPlayerSheet() }
        } label: {
          Text(.macDefaultPlayer)
        }
        Toggle(String(localized: .macOpenEachFilmInANewWindow), isOn: $preferences.opensInNewWindow)
        Toggle(String(localized: .macAddTheOtherFilmsOfAFolder), isOn: $preferences.addsNeighbors)
        Toggle(String(localized: .macStartInFullScreen), isOn: $preferences.startsInFullScreen)
        Toggle(
          String(localized: .macQuitWhenTheLastWindowCloses), isOn: $preferences.quitsWithLastWindow
        )
      }
      Section {
        Toggle(String(localized: .macMenuBarPlayer), isOn: $showMenuBarPlayer)
      }
      Section(String(localized: .macPrivacy)) {
        Toggle(String(localized: .macHideSpoilers), isOn: $preferences.hidesSpoilers)
          .onChange(of: preferences.hidesSpoilers) {
            if preferences.hidesSpoilers { Windows.shared.clearArtwork() }
          }
        Toggle(String(localized: .macRememberRecentItems), isOn: $preferences.remembersHistory)
          .onChange(of: preferences.remembersHistory) {
            if !preferences.remembersHistory {
              NSDocumentController.shared.clearRecentDocuments(nil)
              Windows.shared.clearArtwork()
            }
          }
        Toggle(String(localized: .macShowPreviewsInRecents), isOn: $preferences.showsPosters)
          .onChange(of: preferences.showsPosters) {
            if !preferences.showsPosters { Windows.shared.clearArtwork() }
          }
          .disabled(!preferences.remembersHistory)
        Button(String(localized: .macClearHistoryDialog)) { confirmsClear = true }
          .confirmationDialog(
            String(localized: .macClearHistoryPlaybackPositionsAndPreviews),
            isPresented: $confirmsClear
          ) {
            Button(String(localized: .macClearHistory), role: .destructive) {
              Windows.shared.forgetAll()
            }
          }
      }
      Section {
        LabeledContent(String(localized: .macSavePicturesTo)) {
          Button(preferences.pictureFolder.lastPathComponent) { Task { await pickFolder() } }
        }
      }
    }
  }

  private func pickFolder() async {
    let panel = NSOpenPanel()
    panel.canChooseDirectories = true
    panel.canChooseFiles = false
    panel.canCreateDirectories = true
    panel.directoryURL = preferences.pictureFolder
    if await panel.begin() == .OK, let folder = panel.url { preferences.pictureFolder = folder }
  }
}

private struct PlaybackSettings: View {
  @Bindable var preferences: Preferences

  var body: some View {
    Form {
      Section {
        Toggle(String(localized: .macGoOnWhereAFilmStopped), isOn: $preferences.resumes)
        Toggle(String(localized: .macPlayTheNextFilmOfThePlaylist), isOn: $preferences.playsNext)
        Toggle(String(localized: .macShowUpNextBeforeAVideoEnds), isOn: $preferences.showsUpNext)
          .disabled(!preferences.playsNext)
        Toggle(String(localized: .macPauseWhenAWindowGoesToThe), isOn: $preferences.pausesInDock)
        Toggle(
          String(localized: .macPauseFilmsWhenTheDisplaySleeps), isOn: $preferences.pausesUnwatched)
        if ImageAnalyzer.isSupported {
          Toggle(String(localized: .macSelectTextInAPausedPicture), isOn: $preferences.readsText)
        }
      } footer: {
        Text(
          String(localized: .macFilesThatXvpFoundNextToA)
        )
        .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      Section {
        Picker(String(localized: .macSkip), selection: $preferences.skip) {
          ForEach(Preferences.skips, id: \.self) {
            Text(String(localized: .macSkipSeconds($0))).tag($0)
          }
        }
        Picker(String(localized: .macLanguageOfTheSound), selection: $preferences.audioLanguage) {
          Text(String(localized: .macAsTheFilmPrefers)).tag("")
          Divider()
          LanguageChoices()
        }
      }
    }
  }
}

private struct SubtitleSettings: View {
  @Bindable var preferences: Preferences

  var body: some View {
    Form {
      Section {
        Picker(String(localized: .macShowSubtitles), selection: $preferences.subtitleLanguage) {
          Text(String(localized: .macAsTheMacIsSet)).tag("")
          Text(String(localized: .macNever)).tag(Preferences.noSubtitles)
          Divider()
          LanguageChoices()
        }
        Toggle(
          String(localized: .macFindSubtitleFilesNextToAFilm), isOn: $preferences.findsSubtitles)
      }
      Section(String(localized: .macLook)) { SubtitleLookEditor(look: $preferences.subtitles) }
    }
  }
}

private struct ControlSettings: View {
  @Bindable var preferences: Preferences

  var body: some View {
    Form {
      Section {
        Picker(String(localized: .macAClickOnThePicture), selection: $preferences.click) {
          Text(String(localized: .macShowsOrHidesTheControls)).tag(Preferences.Click.controls)
          Text(String(localized: .macPlaysOrPauses)).tag(Preferences.Click.playback)
          Text(String(localized: .macDoesNothing)).tag(Preferences.Click.nothing)
        }
      }
      Section(String(localized: .macTwoFingersOnTheTrackpad)) {
        Toggle(String(localized: .macUpAndDownChangeTheVolume), isOn: $preferences.scrollsVolume)
        Toggle(
          String(localized: .macLeftAndRightMoveThroughTheFilm), isOn: $preferences.scrollsTime)
      }
      Section {
        Toggle(isOn: $preferences.givesTaps) {
          Text(String(localized: .macTapsFromTheTrackpad))
          Text(String(localized: .macFeelTheStartOfAChapterThe))
        }
      }
      Section {
        ToolOptions(preferences: preferences)
      } header: {
        Text(.macControlOptions)
      } footer: {
        Text(.macToolbarHelp)
      }
      Section {
        LabeledContent(String(localized: .macPlaceOfTheControls)) {
          Button(String(localized: .macPutBack)) {
            preferences.controllerPlace = Preferences.controllerHome
          }
          .disabled(preferences.controllerPlace == Preferences.controllerHome)
        }
      }
    }
  }
}

/// The languages of this Mac first, and then the ones that films often have.
private struct LanguageChoices: View {
  var body: some View {
    ForEach(Self.tags, id: \.self) { tag in
      Text(Locale.current.localizedString(forLanguageCode: tag) ?? tag).tag(tag)
    }
  }

  private static let tags: [String] = {
    let own = Locale.preferredLanguages.compactMap {
      Locale(identifier: $0).language.languageCode?.identifier
    }
    let common = [
      "en", "es", "fr", "de", "it", "pt", "nl", "sv", "da", "nb", "fi", "pl", "cs", "tr", "el",
      "ru", "uk", "ar", "he", "fa", "hi", "ja", "ko", "zh", "vi", "th", "id",
    ]
    var seen: Set<String> = []
    return (own + common).filter { seen.insert($0).inserted }
  }()
}
