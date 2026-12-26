import AVKit
import SwiftUI

/// Open the system media route picker. AVPlayer can send supported video
/// to an external display. The Rust reader keeps video on its local layer
/// and uses its local audio output. On macOS only native video exposes the picker.
public struct XVPRoutePicker: View {
  private let player: XVPPlayer

  public init(_ player: XVPPlayer) { self.player = player }

  #if os(macOS)
    var control: SystemPicker {
      let available =
        player.connection != nil && player.allowsExternalVideo && !player.usesSoftwareDecoding
      return SystemPicker(output: available ? player.output : nil)
    }

    /// The button of the system. Empty if AVPlayer does not play, or may not send video away.
    public var body: some View {
      if control.output != nil { control.frame(width: 44, height: 44) }
    }

    struct SystemPicker: NSViewRepresentable {
      let output: AVPlayer?

      func makeNSView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView(frame: .zero)
        configure(picker)
        return picker
      }

      func updateNSView(_ picker: AVRoutePickerView, context: Context) {
        configure(picker)
      }

      func configure(_ picker: AVRoutePickerView) {
        if picker.player !== output { picker.player = output }
      }

      static func dismantleNSView(_ picker: AVRoutePickerView, coordinator: ()) {
        picker.player = nil
      }
    }
  #else
    var control: SystemPicker {
      SystemPicker(video: player.allowsExternalVideo && !player.usesSoftwareDecoding)
    }

    /// The button of the system.
    public var body: some View {
      #if os(tvOS)
        control.frame(width: 100, height: 100)
      #else
        control.frame(width: 44, height: 44)
      #endif
    }

    struct SystemPicker: UIViewRepresentable {
      let video: Bool

      func makeUIView(context: Context) -> AVRoutePickerView {
        let picker = AVRoutePickerView(frame: .zero)
        configure(picker)
        return picker
      }

      func updateUIView(_ picker: AVRoutePickerView, context: Context) {
        configure(picker)
      }

      func configure(_ picker: AVRoutePickerView) {
        if picker.prioritizesVideoDevices != video { picker.prioritizesVideoDevices = video }
      }
    }
  #endif
}
