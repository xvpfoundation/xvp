import SwiftUI

/// Asks for the address of a stream or a file on a server.
struct AddressView: View {
  @State private var text = ""
  @State private var wasRefused = false

  var body: some View {
    let address = Result { try MediaAddress.url(from: text) }
    VStack(alignment: .leading, spacing: 10) {
      HStack {
        Text(String(localized: .macAddressOfAStreamOrAFile)).font(.headline)
        Spacer()
        if Windows.shared.privateAddress {
          PrivateWindowLabel()
            .font(.callout).foregroundStyle(.secondary)
        }
      }
      HStack {
        TextField(
          String(localized: .macAddress), text: $text,
          prompt: Text(verbatim: String(localized: .macExampleAddress))
        )
        .labelsHidden()
        .textFieldStyle(.roundedBorder)
        .autocorrectionDisabled()
        .onSubmit { open(address) }
        .onChange(of: text) { wasRefused = false }
        Button(String(localized: .macPaste)) { paste() }
      }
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
          Text(String(localized: .macHlsDashSmoothStreamingAndFiles)).font(.callout)
            .foregroundStyle(.secondary)
        }
        Spacer()
        Button(String(localized: .macCancel), role: .cancel) { Windows.shared.close(.address) }
          .keyboardShortcut(.cancelAction)
        Button(String(localized: .macOpen)) { open(address) }
          .keyboardShortcut(.defaultAction).disabled(text.isEmpty)
      }
    }
    .scenePadding().frame(width: 480)

  }

  private func open(_ address: Result<URL, any Error>) {
    guard case .success(let url) = address else {
      wasRefused = true
      return
    }
    Windows.shared.open([url], privately: Windows.shared.privateAddress)
    Windows.shared.close(.address)
  }

  /// Whoever comes here has often just copied an address.
  private func paste() {
    guard let copied = NSPasteboard.general.string(forType: .string),
      copied.contains("://"), let url = try? MediaAddress.url(from: copied)
    else { return }
    text = url.absoluteString
  }
}
