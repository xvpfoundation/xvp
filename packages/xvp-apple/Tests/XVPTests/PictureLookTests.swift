import AVFoundation
import Testing

@testable import XVP

@MainActor struct PictureLookTests {
  private let area = CGRect(x: 0, y: 0, width: 200, height: 100)

  @Test func aPictureKeepsItsLayerUnlessSomebodyWantsAnotherShape() {
    let frame = PictureFrame()
    #expect(frame.layer(in: area) == area)
    #expect(frame.gravity == .resizeAspect)
    #expect(
      frame.visible(CGSize(width: 100, height: 100), in: area)
        == CGRect(x: 50, y: 0, width: 100, height: 100))
    #expect(frame.visible(nil, in: area) == area)
  }

  @Test func aShapeThatSomebodyWantsStretchesThePicture() {
    var frame = PictureFrame(ratio: 1)
    #expect(frame.gravity == .resize)
    #expect(frame.layer(in: area) == CGRect(x: 50, y: 0, width: 100, height: 100))
    frame.scaling = .fill
    #expect(frame.layer(in: area) == CGRect(x: 0, y: -50, width: 200, height: 200))
    frame.scaling = .stretch
    #expect(frame.layer(in: area) == area)
    for wrong in [0, -1, CGFloat.nan, .infinity] {
      #expect(PictureFrame(ratio: wrong).layer(in: area) == area)
    }
  }

  @Test func aTurnedPictureHasTheOtherShape() {
    let turned = PictureFrame(ratio: 2, transform: XVPVideoTransform(clockwiseQuarterTurns: 1))
    #expect(turned.layer(in: area) == CGRect(x: 75, y: 0, width: 50, height: 100))
    let free = PictureFrame(transform: XVPVideoTransform(clockwiseQuarterTurns: 3))
    #expect(
      free.visible(CGSize(width: 200, height: 100), in: area)
        == CGRect(x: 75, y: 0, width: 50, height: 100))
  }

  @Test func colorsStayInTheirRange() {
    #expect(VideoColors.original.valid == .original)
    let wild = VideoColors(brightness: -7, contrast: .nan, saturation: 9)
    #expect(wild.valid == VideoColors(brightness: -1, contrast: 1, saturation: 2))
  }

  #if os(macOS)
    @Test func theSmallWindowGetsTheWholePictureAndTheViewACenteredNote() {
      let host = CALayer()
      host.bounds = CGRect(x: 0, y: 0, width: 800, height: 450)
      let picture = CALayer()
      host.addSublayer(picture)
      var attachment = SampleView.Attachment()
      attachment.attach(picture, to: host)
      attachment.layout(in: host)
      #expect(picture.bounds.size == host.bounds.size && !picture.isInSmallWindow)

      picture.enterSmallWindow(CGSize(width: 320, height: 180))
      #expect(picture.bounds.size == CGSize(width: 320, height: 180))
      // The note has the size of the layer.
      #expect(picture.frame.origin == CGPoint(x: 240, y: 135))

      // The window of the film changes, and the small one does not.
      host.bounds.size = CGSize(width: 1000, height: 650)
      attachment.layout(in: host)
      #expect(picture.bounds.size == CGSize(width: 320, height: 180))
      #expect(picture.frame.origin == CGPoint(x: 340, y: 235))

      picture.leaveSmallWindow()
      attachment.layout(in: host)
      #expect(picture.frame == host.bounds && !picture.isInSmallWindow)
    }
  #endif
}
