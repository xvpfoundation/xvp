import SwiftUI

/// Asks for the address of a stream or a file on a server.
struct AddressView: View {
  @State private var text = ""
  @State private var wasRefused = false

  var body: some View {
    let address = Result { try MediaAddress.url(from: text) }
    VStack(alignment: .leading, spacing: 10) {
      Text("Address of a stream or a file").font(.headline)
      TextField("Address", text: $text, prompt: Text(verbatim: "https://example.com/film.m3u8"))
        .labelsHidden()
        .textFieldStyle(.roundedBorder)
        .autocorrectionDisabled()
        .onSubmit { open(address) }
        .onChange(of: text) { wasRefused = false }
      HStack(alignment: .firstTextBaseline) {
        // Nobody wants to hear that an address is wrong while they still type it.
        if wasRefused, case .failure(let refusal) = address {
          Label {
            Text(refusal.localizedDescription)
          } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.red)
          }
          .font(.callout).fixedSize(horizontal: false, vertical: true)
        } else {
          Text("HLS, DASH, Smooth Streaming and files").font(.callout).foregroundStyle(.secondary)
        }
        Spacer()
        Button("Cancel", role: .cancel) { Windows.shared.close(.address) }
          .keyboardShortcut(.cancelAction)
        Button("Open") { open(address) }
          .keyboardShortcut(.defaultAction).disabled(text.isEmpty)
      }
    }
    .scenePadding().frame(width: 480)
    .onAppear { paste() }
  }

  private func open(_ address: Result<URL, any Error>) {
    guard case .success(let url) = address else {
      wasRefused = true
      return
    }
    Windows.shared.open([url])
    Windows.shared.close(.address)
  }

  /// Whoever comes here has often just copied an address.
  private func paste() {
    guard text.isEmpty, let copied = NSPasteboard.general.string(forType: .string),
      copied.contains("://"), let url = try? MediaAddress.url(from: copied)
    else { return }
    text = url.absoluteString
  }
}
