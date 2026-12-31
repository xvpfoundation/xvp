import SwiftUI

struct AboutView: View {
  static let website = URL(string: "https://xvpfoundation.com/platforms/macos/")!
  private static let repository = URL(string: "https://github.com/xvpfoundation/xvp")!

  struct Profile {
    let name: LocalizedStringResource
    let url: URL
    let icon: NSImage?

    init(_ name: LocalizedStringResource, _ address: String, _ symbol: String) {
      self.name = name
      url = URL(string: address)!
      icon = Bundle.module.url(forResource: symbol, withExtension: "svg").flatMap(
        NSImage.init(contentsOf:))
    }
  }

  static let profiles = [
    Profile(.macSocialX, "https://x.com/xvpfoundation", "SocialX"),
    Profile(.macLinkedIn, "https://www.linkedin.com/company/xvpfoundation/", "LinkedIn"),
    Profile(.macInstagram, "https://instagram.com/xvpfoundation", "Instagram"),
  ]

  private let version = Self.version(in: Bundle.main.infoDictionary ?? [:])
  @Environment(\.accessibilityReduceMotion) private var still
  @State private var document: AboutDocument?
  @State private var overIcon = false
  @State private var overVersion = false
  @State private var copied = false
  @FocusState private var focused: Bool

  static func version(in info: [String: Any]) -> String? {
    guard let version = info["CFBundleShortVersionString"] as? String, !version.isEmpty else {
      return nil
    }
    guard let build = info["CFBundleVersion"] as? String, !build.isEmpty else { return version }
    return "\(version) (\(build))"
  }

  static func copy(_ version: String, to board: NSPasteboard) -> Bool {
    board.clearContents()
    return board.setString(String(localized: .macXvp) + " " + version, forType: .string)
  }

  static func report(version: String?) -> URL {
    var url = repository.appending(path: "issues/new").appending(
      queryItems: [URLQueryItem(name: "template", value: "problem.yml")])
    if let version {
      let name = String(localized: .macXvp)
      url.append(queryItems: [URLQueryItem(name: "title", value: "[\(name) \(version) · macOS] ")])
    }
    return url
  }

  var body: some View {
    VStack(spacing: 0) {
      Image(nsImage: NSApp.applicationIconImage)
        .resizable().scaledToFit().frame(width: 108, height: 108)
        .scaleEffect(overIcon && !still ? 1.04 : 1)
        .animation(still ? nil : .smooth(duration: 0.22), value: overIcon)
        .onHover { overIcon = $0 }
        .accessibilityHidden(true)
      Text(.macXvp).font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
      if let version { versionButton(version).padding(.top, 5) }
      HStack(spacing: 10) {
        Link(destination: Self.website) {
          Label(String(localized: .macWebsite), systemImage: "globe")
        }
        Link(destination: Self.repository) {
          Label(
            String(localized: .macGithub), systemImage: "chevron.left.forwardslash.chevron.right")
        }
      }
      .buttonStyle(.bordered).controlSize(.large).padding(.top, 20)
      HStack(spacing: 18) {
        Link(
          String(localized: .macReleaseNotes),
          destination: Self.repository.appending(path: "releases"))
        Link(String(localized: .macReportAnIssue), destination: Self.report(version: version))
      }
      .padding(.top, 14)
      HStack(spacing: 10) {
        ForEach(Self.profiles, id: \.url) { profile in
          Link(destination: profile.url) {
            if let icon = profile.icon {
              Image(nsImage: icon).renderingMode(.template).resizable()
                .frame(width: 17, height: 17)
                .frame(width: 30, height: 30).contentShape(Rectangle())
            } else {
              Text(profile.name)
            }
          }
          .accessibilityLabel(Text(profile.name))
          .help(Text(profile.name))
        }
      }
      .buttonStyle(.borderless)
      .foregroundStyle(.secondary)
      .padding(.top, 12)
      Divider().padding(.vertical, 16)
      HStack(spacing: 14) {
        Button(String(localized: .macAcknowledgments)) { document = .acknowledgments }
        Button(String(localized: .macLicense)) { document = .license }
      }
      .buttonStyle(.link)
      .font(.subheadline)
    }
    .multilineTextAlignment(.center)
    .padding(.horizontal, 24).padding(.top, 30).padding(.bottom, 22)
    .frame(width: 380)
    .sheet(item: $document) { NoticeSheet(document: $0) }
  }

  private func versionButton(_ version: String) -> some View {
    Button {
      copied = Self.copy(version, to: .general)
      if copied {
        AccessibilityNotification.Announcement(String(localized: .macVersionCopied)).post()
      }
    } label: {
      HStack(spacing: 5) {
        Text(.macVersion(version))
        Image(systemName: copied ? "checkmark" : "doc.on.doc")
          .frame(width: 14)
          .opacity(copied || focused || overVersion ? 1 : 0)
          .accessibilityHidden(true)
      }
      .padding(.leading, 19).padding(.vertical, 3).contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .font(.subheadline)
    .foregroundStyle(copied || overVersion ? Color.brand : .secondary)
    .focused($focused)
    .onHover { overVersion = $0 }
    .help(Text(copied ? .macVersionCopied : .macCopyVersion))
    .accessibilityLabel(Text(.macCopyVersion))
    .accessibilityValue(Text(.macVersion(version)))
    .task(id: copied) {
      guard copied else { return }
      try? await Task.sleep(for: .seconds(1.6))
      if !Task.isCancelled { copied = false }
    }
  }
}

private enum AboutDocument: Identifiable {
  case acknowledgments, license
  var id: Self { self }

  var title: LocalizedStringResource {
    self == .license ? .macLicense : .macAcknowledgments
  }
}

nonisolated struct LibraryNotice: Sendable {
  let name: String
  let text: String

  func matches(_ query: String) -> Bool {
    let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
    return term.isEmpty || name.localizedStandardContains(term)
  }

  @concurrent static func read(in folder: URL) async throws -> [Self] {
    let files = FileManager.default
    let file = folder.appending(path: "Rust.txt")
    let rust = try String(contentsOf: file, encoding: .utf8)
    // The packager joins the Rust notices under one name, version and license per crate.
    let headers = rust.matches(of: /(?m)^([\w-]+ \d+\.\d+\.\S+) \(.+\)$/)
    var entries: [Self] = []
    for (index, header) in headers.enumerated() {
      let start = index == 0 ? rust.startIndex : header.range.lowerBound
      let end = index + 1 == headers.count ? rust.endIndex : headers[index + 1].range.lowerBound
      entries.append(Self(name: String(header.1), text: String(rust[start..<end])))
    }
    if headers.isEmpty {
      entries.append(Self(name: file.deletingPathExtension().lastPathComponent, text: rust))
    }

    // Some codecs have several notices with identical filenames in different folders.
    let contents = try files.contentsOfDirectory(
      at: folder, includingPropertiesForKeys: [.isDirectoryKey], options: .skipsHiddenFiles)
    for library in contents where library.hasDirectoryPath {
      let paths = try files.subpathsOfDirectory(atPath: library.path).sorted()
      let texts = try paths.compactMap { path -> String? in
        let file = library.appending(path: path)
        guard try file.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else {
          return nil
        }
        return String(decoding: try Data(contentsOf: file), as: UTF8.self)
      }
      if !texts.isEmpty {
        entries.append(Self(name: library.lastPathComponent, text: texts.joined(separator: "\n\n")))
      }
    }
    return entries.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
  }
}

private struct NoticeSheet: View {
  let document: AboutDocument
  @Environment(\.dismiss) private var dismiss
  @State private var notices: [LibraryNotice] = []
  @State private var failed = false

  var body: some View {
    let width: CGFloat = document == .license ? 654 : 860
    let available = NSScreen.main?.visibleFrame.insetBy(dx: 20, dy: 30)
    VStack(spacing: 12) {
      Text(document.title).font(.headline).accessibilityAddTraits(.isHeader)
      Group {
        if failed {
          ContentUnavailableView(String(localized: .macNoticesUnavailable), systemImage: "doc")
        } else if notices.isEmpty {
          ProgressView()
        } else if document == .acknowledgments {
          LibraryNotices(notices: notices)
        } else if let license = notices.first {
          NoticeReader(notice: license)
        }
      }
      .frame(maxWidth: .infinity, maxHeight: .infinity)
      HStack {
        Spacer()
        Button(String(localized: .macClose)) { dismiss() }.keyboardShortcut(.cancelAction)
      }
    }
    .padding(18)
    .frame(
      width: min(width, max(380, available?.width ?? width)),
      height: min(480, max(280, available?.height ?? 480))
    )
    .task {
      guard let folder = Bundle.main.url(forResource: "Licenses", withExtension: nil) else {
        failed = true
        return
      }
      do {
        if document == .license {
          let text = try String(contentsOf: folder.appending(path: "XVP.txt"), encoding: .utf8)
          notices = [LibraryNotice(name: String(localized: .macXvp), text: text)]
        } else {
          notices = try await LibraryNotice.read(in: folder)
        }
      } catch {
        failed = true
      }
    }
  }
}

struct LibraryNotices: View {
  let notices: [LibraryNotice]
  @State private var query = ""
  @State private var selection: String?
  @FocusState private var searching: Bool

  var body: some View {
    let filtered = notices.filter { $0.matches(query) }
    let entry = filtered.first(where: { $0.name == selection }) ?? filtered.first
    let selected = Binding(get: { entry?.name }, set: { selection = $0 })
    return HStack(spacing: 16) {
      VStack {
        TextField(String(localized: .macFindALibrary), text: $query)
          .textFieldStyle(.roundedBorder)
          .focused($searching)
          .onAppear { searching = true }
        List(filtered, id: \.name, selection: selected) { notice in
          Text(verbatim: notice.name)
        }
        // Growing a filtered list in place can reenter the AppKit table delegate.
        .id(filtered.map(\.name))
      }
      .frame(width: 190)
      if let entry {
        NoticeReader(notice: entry)
      } else {
        ContentUnavailableView.search(text: query)
          .frame(maxWidth: .infinity, maxHeight: .infinity)
      }
    }
  }
}

private struct NoticeReader: View {
  let notice: LibraryNotice

  var body: some View {
    GroupBox {
      ScrollView {
        Text(verbatim: notice.text)
          .font(.callout.monospaced())
          .textSelection(.enabled)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(8)
      }
      .id(notice.name)
    }
  }
}
