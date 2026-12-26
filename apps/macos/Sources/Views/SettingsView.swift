import SwiftUI
import VisionKit

struct SettingsView: View {
  var body: some View {
    TabView {
      Tab("General", systemImage: "gearshape") { GeneralSettings(preferences: .shared) }
      Tab("Playback", systemImage: "play.circle") { PlaybackSettings(preferences: .shared) }
      Tab("Subtitles", systemImage: "captions.bubble") { SubtitleSettings(preferences: .shared) }
      Tab("Controls", systemImage: "hand.tap") { ControlSettings(preferences: .shared) }
    }
    .formStyle(.grouped)
    .frame(width: 480)
    .fixedSize(horizontal: false, vertical: true)
  }
}

private struct GeneralSettings: View {
  @Bindable var preferences: Preferences

  var body: some View {
    Form {
      Section {
        Toggle("Open each film in a new window", isOn: $preferences.opensInNewWindow)
        Toggle("Add the other films of a folder to the playlist", isOn: $preferences.addsNeighbors)
        Toggle("Start in full screen", isOn: $preferences.startsInFullScreen)
        Toggle("Quit when the last window closes", isOn: $preferences.quitsWithLastWindow)
      }
      Section {
        LabeledContent("Save pictures to") {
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
        Toggle("Go on where a film stopped", isOn: $preferences.resumes)
        Toggle("Play the next film of the playlist", isOn: $preferences.playsNext)
        Toggle("Pause when a window goes to the Dock", isOn: $preferences.pausesInDock)
        Toggle("Pause films when the display sleeps", isOn: $preferences.pausesUnwatched)
        if ImageAnalyzer.isSupported {
          Toggle("Select text in a paused picture", isOn: $preferences.readsText)
        }
      } footer: {
        Text(
          "Files that XVP found next to a film follow by themselves if they are songs or episodes."
        )
        .font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.leading)
        .frame(maxWidth: .infinity, alignment: .leading)
      }
      Section {
        Picker("Skip", selection: $preferences.skip) {
          ForEach(Preferences.skips, id: \.self) { Text("\($0) seconds").tag($0) }
        }
        Picker("Language of the sound", selection: $preferences.audioLanguage) {
          Text("As the film prefers").tag("")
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
        Picker("Show subtitles", selection: $preferences.subtitleLanguage) {
          Text("As the Mac is set").tag("")
          Text("Never").tag(Preferences.noSubtitles)
          Divider()
          LanguageChoices()
        }
        Toggle("Find subtitle files next to a film", isOn: $preferences.findsSubtitles)
      }
      Section("Look") { SubtitleLookEditor(look: $preferences.subtitles) }
    }
  }
}

private struct ControlSettings: View {
  @Bindable var preferences: Preferences

  var body: some View {
    Form {
      Section {
        Picker("A click on the picture", selection: $preferences.click) {
          Text("Shows or hides the controls").tag(Preferences.Click.controls)
          Text("Plays or pauses").tag(Preferences.Click.playback)
          Text("Does nothing").tag(Preferences.Click.nothing)
        }
      }
      Section("Two fingers on the trackpad") {
        Toggle("Up and down change the volume", isOn: $preferences.scrollsVolume)
        Toggle("Left and right move through the film", isOn: $preferences.scrollsTime)
      }
      Section {
        Toggle(isOn: $preferences.givesTaps) {
          Text("Taps from the trackpad")
          Text("Feel the start of a chapter, the ends of a film and normal values.")
        }
      }
      Section {
        LabeledContent("Place of the controls") {
          Button("Put Back") { preferences.controllerPlace = Preferences.controllerHome }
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
