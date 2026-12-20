// アプリアイコン (assets/icon.png, 1024×1024) を描く。
//   swift scripts/icon.swift assets/icon.png
// 青緑の角丸の上に、傾いた「A」のカードと手前の「Q」のカードを重ねる。
import AppKit

let size: CGFloat = 1024
let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "assets/icon.png"
let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: Int(size), pixelsHigh: Int(size),
                           bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                           colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
let ctx = NSGraphicsContext.current!.cgContext

// macOS のアイコンの基準: 1024 の中に 824 の角丸
let bg = CGRect(x: 100, y: 100, width: 824, height: 824)
let bgPath = CGPath(roundedRect: bg, cornerWidth: 185, cornerHeight: 185, transform: nil)
ctx.saveGState()
ctx.setShadow(offset: CGSize(width: 0, height: -10), blur: 24, color: NSColor.black.withAlphaComponent(0.35).cgColor)
ctx.addPath(bgPath)
ctx.setFillColor(NSColor.black.cgColor)
ctx.fillPath()
ctx.restoreGState()
ctx.saveGState()
ctx.addPath(bgPath)
ctx.clip()
let gradient = CGGradient(colorsSpace: CGColorSpaceCreateDeviceRGB(),
                          colors: [NSColor(red: 0.07, green: 0.62, blue: 0.60, alpha: 1).cgColor,
                                   NSColor(red: 0.05, green: 0.32, blue: 0.45, alpha: 1).cgColor] as CFArray,
                          locations: [0, 1])!
ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: 924), end: CGPoint(x: 0, y: 100), options: [])
ctx.restoreGState()

func card(center: CGPoint, angle: CGFloat, fill: NSColor, letter: String, letterColor: NSColor, tag: NSColor,
          letterAt: CGPoint = .zero, letterSize: CGFloat = 250) {
    ctx.saveGState()
    ctx.translateBy(x: center.x, y: center.y)
    ctx.rotate(by: angle * .pi / 180)
    let r = CGRect(x: -250, y: -175, width: 500, height: 350)
    ctx.setShadow(offset: CGSize(width: 0, height: -14), blur: 30, color: NSColor.black.withAlphaComponent(0.35).cgColor)
    ctx.addPath(CGPath(roundedRect: r, cornerWidth: 36, cornerHeight: 36, transform: nil))
    ctx.setFillColor(fill.cgColor)
    ctx.fillPath()
    ctx.setShadow(offset: .zero, blur: 0, color: nil)
    // 左上のラベル
    ctx.addPath(CGPath(roundedRect: CGRect(x: -205, y: 95, width: 110, height: 38), cornerWidth: 8, cornerHeight: 8, transform: nil))
    ctx.setFillColor(tag.cgColor)
    ctx.fillPath()
    let font = NSFont.systemFont(ofSize: letterSize, weight: .heavy)
    let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: letterColor]
    let s = NSAttributedString(string: letter, attributes: attrs)
    let b = s.size()
    s.draw(at: CGPoint(x: letterAt.x - b.width / 2, y: letterAt.y - b.height / 2 - 25))
    ctx.restoreGState()
}

card(center: CGPoint(x: 560, y: 590), angle: 12, fill: NSColor(white: 0.90, alpha: 1), letter: "A",
     letterColor: NSColor(red: 0.05, green: 0.32, blue: 0.45, alpha: 1), tag: NSColor(white: 0.55, alpha: 1),
     letterAt: CGPoint(x: 140, y: 60), letterSize: 190)
card(center: CGPoint(x: 470, y: 430), angle: -6, fill: .white, letter: "Q",
     letterColor: NSColor(white: 0.12, alpha: 1), tag: NSColor(white: 0.2, alpha: 1))

NSGraphicsContext.restoreGraphicsState()
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
print("作成しました: \(out)")
