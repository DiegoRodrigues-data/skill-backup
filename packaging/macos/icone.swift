// Desenha o ícone do Skill Backup (1024x1024) em PNG.
// Uso: swift packaging/macos/icone.swift saida.png
import AppKit

let lado = 1024
let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: lado, pixelsHigh: lado, bitsPerSample: 8,
    samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
    bytesPerRow: 0, bitsPerPixel: 0)!
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)!
let g = NSGraphicsContext.current!.cgContext
let rgb = CGColorSpaceCreateDeviceRGB()

func cor(_ r: CGFloat, _ gr: CGFloat, _ b: CGFloat, _ a: CGFloat = 1) -> CGColor {
    CGColor(colorSpace: rgb, components: [r, gr, b, a])!
}
func arredondado(_ r: CGRect, _ raio: CGFloat, _ c: CGColor) {
    g.setFillColor(c)
    g.addPath(CGPath(roundedRect: r, cornerWidth: raio, cornerHeight: raio, transform: nil))
    g.fillPath()
}

// fundo: quadrado arredondado com degradê azul (margem padrão dos ícones do macOS)
let fundo = CGRect(x: 100, y: 100, width: 824, height: 824)
g.saveGState()
g.addPath(CGPath(roundedRect: fundo, cornerWidth: 185, cornerHeight: 185, transform: nil))
g.clip()
let grad = CGGradient(
    colorsSpace: rgb, colors: [cor(0.20, 0.52, 0.98), cor(0.06, 0.25, 0.72)] as CFArray,
    locations: [0, 1])!
g.drawLinearGradient(grad, start: CGPoint(x: 0, y: 924), end: CGPoint(x: 0, y: 100), options: [])
g.restoreGState()

// dois cartões: a cópia (atrás, translúcida) e o original (na frente)
arredondado(CGRect(x: 356, y: 408, width: 400, height: 380), 46, cor(1, 1, 1, 0.42))
arredondado(CGRect(x: 268, y: 300, width: 400, height: 400), 46, cor(1, 1, 1))
for (y, largura, alfa) in [(606.0, 290.0, 0.95), (530.0, 210.0, 0.55), (454.0, 250.0, 0.55)] {
    arredondado(CGRect(x: 322, y: y, width: largura, height: 36), 18, cor(0.10, 0.36, 0.86, alfa))
}

// selo: seta para cima (backup)
let centro = CGPoint(x: 700, y: 318)
g.setFillColor(cor(0.08, 0.30, 0.78))
g.fillEllipse(in: CGRect(x: centro.x - 142, y: centro.y - 142, width: 284, height: 284))
g.setFillColor(cor(0.18, 0.76, 0.45))
g.fillEllipse(in: CGRect(x: centro.x - 120, y: centro.y - 120, width: 240, height: 240))
g.setStrokeColor(cor(1, 1, 1))
g.setLineWidth(34)
g.setLineCap(.round)
g.setLineJoin(.round)
g.move(to: CGPoint(x: centro.x, y: centro.y - 58))
g.addLine(to: CGPoint(x: centro.x, y: centro.y + 56))
g.move(to: CGPoint(x: centro.x - 54, y: centro.y + 4))
g.addLine(to: CGPoint(x: centro.x, y: centro.y + 60))
g.addLine(to: CGPoint(x: centro.x + 54, y: centro.y + 4))
g.strokePath()

let saida = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "icone.png"
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: saida))
