import CoreText
import SwiftUI
import XVPBridge

/// One measured box for each authored region, positioned cue or plain stack.
struct PositionedCaptions: View {
  let cues: [XVPCue]
  let style: CaptionAppearance
  let bottomInset: CGFloat
  @Environment(\.self) private var environment

  private var font: CTFont {
    if #available(iOS 26, macOS 26, tvOS 26, *) {
      return style.font.resolve(in: environment.fontResolutionContext).ctFont
    }
    #if os(macOS) || os(tvOS)
      return style.headline
    #else
      return UIFont.preferredFont(forTextStyle: .headline) as CTFont
    #endif
  }

  private var groups: [[XVPCue]] {
    var result: [[XVPCue]] = []
    for cue in cues.prefix(8) {
      if let n = result.firstIndex(where: { group in
        guard let p = cue.placement else { return group.first?.placement == nil }
        guard let id = p.region?.index else { return false }
        return id == group.first?.placement?.region?.index
      }) {
        result[n].append(cue)
      } else {
        result.append([cue])
      }
    }
    return result
  }

  var body: some View {
    GeometryReader { area in
      let items = groups
      let line = ceil(CTFontGetAscent(font) + CTFontGetDescent(font) + CTFontGetLeading(font))
      CaptionArrangement(points: items.map { $0[0].placement }, line: line, bottom: bottomInset) {
        ForEach(items.indices, id: \.self) { i in
          let group = items[i]
          let point = group[0].placement
          Group {
            if let point, point.direction != .horizontal {
              vertical(group[0].text, point: point, bounds: area.size, line: line)
            } else {
              horizontal(group, bounds: area.size, line: line)
            }
          }
          .modifier(CaptionBox(style: style))
          .accessibilityLabel(group.map(\.text).joined(separator: "\n"))
        }
      }
      .frame(width: area.size.width, height: area.size.height)
    }
    .clipped()
    // A place in the picture is the same in every language. The letters know by themselves
    // which way they run.
    .environment(\.layoutDirection, .leftToRight)
  }

  private func horizontal(_ group: [XVPCue], bounds: CGSize, line: CGFloat) -> some View {
    let p = group[0].placement
    let width = p?.size.map { max(1, bounds.width * CGFloat($0) - 12) }
    let height = p?.region.map { min(bounds.height, line * CGFloat($0.lines)) }
    let alignment: TextAlignment =
      (p?.align == 0) ? .leading : (p?.align == 1) ? .trailing : .center
    let anchor: Alignment =
      alignment == .leading ? .leading : alignment == .trailing ? .trailing : .center
    let text = group.reduce(into: AttributedString()) { value, cue in
      if !value.characters.isEmpty { value.append(AttributedString("\n")) }
      value.append(cue.styledText(using: style.foreground))
    }
    return Text(text).font(style.font).multilineTextAlignment(alignment)
      .foregroundStyle(style.foreground)
      .fixedSize(horizontal: false, vertical: true)
      .frame(width: width, alignment: anchor)
      .frame(height: height, alignment: p?.region?.scrollUp == true ? .bottom : .top)
      .clipped()
  }

  private func vertical(_ text: String, point: XVPCue.Placement, bounds: CGSize, line: CGFloat)
    -> some View
  {
    #if os(tvOS)
      // TV text styles assume a living-room screen. On an inline tile, scale
      // vertical advances and column widths together. Preserve the selected
      // typeface and relative size, and never shrink more than twofold.
      let scale = min(1, max(0.5, bounds.height / 540))
      let original = self.font
      let font =
        scale == 1
        ? original
        : CTFontCreateCopyWithAttributes(original, CTFontGetSize(original) * scale, nil, nil)
      let line = ceil(CTFontGetAscent(font) + CTFontGetDescent(font) + CTFontGetLeading(font))
    #endif
    let height = max(1, bounds.height * (point.size ?? 0.9) - 12)
    let limit = max(1, bounds.width - 12)
    let flow: CTFrameProgression = point.direction == .left ? .rightToLeft : .leftToRight
    let attrs = [kCTFrameProgressionAttributeName: NSNumber(value: flow.rawValue)] as CFDictionary
    let run = NSAttributedString(
      string: text,
      attributes: [
        .font: font, .verticalGlyphForm: 1,
        NSAttributedString.Key(kCTForegroundColorAttributeName as String): style.foreground
          .resolve(in: environment).cgColor,
      ])
    let setter = CTFramesetterCreateWithAttributedString(run)
    let all = CFRange(location: 0, length: 0)
    // Font fallback can require a wider column than the host font's
    // line height. Verify the fitted range before narrowing the box.
    func layout(_ width: CGFloat) -> CTFrame {
      let path = CGPath(rect: CGRect(x: 0, y: 0, width: width, height: height), transform: nil)
      return CTFramesetterCreateFrame(setter, all, path, attrs)
    }
    let full = layout(limit)
    let visible = CTFrameGetVisibleStringRange(full).length
    let columns = CFArrayGetCount(CTFrameGetLines(full))
    var width = min(limit, ceil(CGFloat(max(1, columns)) * line))
    while width > 0 && width < limit
      && CTFrameGetVisibleStringRange(layout(width)).length < visible
    {
      width = min(limit, width * 2)
    }
    let frame = layout(width)
    return Canvas { context, size in
      context.withCGContext { cg in
        cg.textMatrix = .identity
        cg.translateBy(x: 0, y: size.height)
        cg.scaleBy(x: 1, y: -1)
        CTFrameDraw(frame, cg)
      }
    }.frame(width: width, height: height).clipped()
  }
}

/// What makes text readable over any picture.
struct CaptionBox: ViewModifier {
  let style: CaptionAppearance

  func body(content: Content) -> some View {
    edged(content).padding(6)
      .background(style.background, in: .rect(cornerRadius: 5))
      .background(style.window, in: .rect(cornerRadius: 5))
  }

  @ViewBuilder private func edged(_ text: Content) -> some View {
    switch style.edge {
    case .none: text
    case .shadow: text.shadow(color: .black, radius: 2 * width, x: width, y: width)
    case .raised: text.shadow(color: .black, radius: 0, x: width, y: width)
    case .depressed: text.shadow(color: .black, radius: 0, x: -width, y: -width)
    case .outline:
      text.shadow(color: .black, radius: 0, x: width, y: width)
        .shadow(color: .black, radius: 0, x: -width, y: -width)
        .shadow(color: .black, radius: 0, x: width, y: -width)
        .shadow(color: .black, radius: 0, x: -width, y: width)
    }
  }

  private var width: CGFloat { style.edgeWidth ?? CaptionAppearance.edgeWidth }
}

private struct CaptionArrangement: Layout {
  let points: [XVPCue.Placement?]
  let line: CGFloat
  let bottom: CGFloat

  func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
    proposal.replacingUnspecifiedDimensions()
  }

  func placeSubviews(
    in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()
  ) {
    guard points.count == subviews.count, bounds.width > 0, bounds.height > 0 else { return }
    let size = ProposedViewSize(bounds.size)
    var boxes = zip(points, subviews).map { point, view in
      let measured = view.sizeThatFits(size)
      var x = (point?.x ?? 0.5) * bounds.width - (point?.anchorX ?? 0.5) * measured.width
      var y = (point?.y ?? 1) * bounds.height - (point?.anchorY ?? 1) * measured.height
      if point == nil { y -= bottom }
      if let point, let n = point.line {
        let offset = CGFloat(n < 0 ? n + 1 : n) * line
        switch point.direction {
        case .horizontal: y += offset
        case .left: x -= offset
        case .right: x += offset
        }
      }
      return XVPCaptionBox(
        x: x, y: y, width: measured.width, height: measured.height,
        direction: point?.direction.rawValue ?? 0)
    }
    let count = UInt(boxes.count)
    guard xvp_apple_v1_place_captions(bounds.width, bounds.height, &boxes, count) != 0 else {
      return
    }
    for (view, box) in zip(subviews, boxes) {
      view.place(
        at: CGPoint(x: bounds.minX + box.x, y: bounds.minY + box.y), anchor: .topLeading,
        proposal: size)
    }
  }
}
