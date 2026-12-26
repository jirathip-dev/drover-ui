// Liquid Glass surfaces (iOS 26), Dynamic Type helpers, and semantic tone badges.
import DroverFFI
import SwiftUI

/// Semantic status tone mapped onto the active palette. `need` is amber and only says that something needs the owner.
public enum Tone: Sendable, Equatable {
    case neutral, good, need, bad, accent, blue, pink, purple, cyan

    init(_ shared: FfiTone) {
        self = switch shared {
        case .muted: .neutral
        case .ok: .good
        case .need: .need
        case .bad: .bad
        case .accent: .accent
        case .blue: .blue
        case .pink: .pink
        case .purple: .purple
        case .cyan: .cyan
        }
    }

    public func color(in palette: Palette) -> Color { shared.color(palette) }
}

extension View {
    /// Text at `size` points scaling with Dynamic Type (capped at xxxLarge) in the look's font design.
    internal func ui(_ size: CGFloat, _ weight: Font.Weight = .regular, _ look: Look) -> some View {
        modifier(ScaledText(size: size, weight: weight, design: look.design))
    }

    /// Monospace text for SHAs, logs, telemetry, and numeric counters.
    internal func mono(_ size: CGFloat, _ weight: Font.Weight = .regular) -> some View {
        font(.system(size: size, weight: weight, design: .monospaced))
            .monospacedDigit()
    }

    /// Applies the look's card surface: Liquid Glass in Modern, ruled border in Terminal, warm frame in Scene.
    internal func surface(_ look: Look, radius: CGFloat = 18, interactive: Bool = false) -> some View {
        modifier(SurfaceModifier(look: look, radius: radius, interactive: interactive))
    }

    /// A raised card or button: soft gradient and shadow from the shared look.
    internal func lifted(_ look: Look, radius: Int16) -> some View {
        background { SoftShape(look: look, radius: CGFloat(radius)) }
    }

    /// The card around a list of rows. A row that is swiped aside stays inside it.
    internal func softCard(_ look: Look) -> some View {
        padding(.horizontal, 14).clipped().lifted(look, radius: look.soft.cardRadius)
    }

    /// The slightly sunk search field.
    internal func sunk(_ look: Look) -> some View {
        let shape = RoundedRectangle(cornerRadius: CGFloat(look.soft.fieldRadius), style: .continuous)
        return background {
            shape.fill(look.soft.sunk.reduce(AnyShapeStyle(Color.gray.opacity(0.1))) { AnyShapeStyle($0.shadow($1.inner)) })
        }
    }

    /// Raised card for dense tabular lists and sheets.
    internal func panelCard(_ look: Look, radius: CGFloat = 14) -> some View {
        background { SoftShape(look: look, radius: look.radius(radius)) }
    }
}

extension FfiShadow {
    fileprivate var color: Color { .hex(rgb).opacity(Double(opacity) / 1000) }
    fileprivate var inner: ShadowStyle { .inner(color: color, radius: CGFloat(blur) / 2, y: CGFloat(y)) }
}

private struct SoftShape: View {
    let look: Look
    let radius: CGFloat

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        let palette = look.palette
        let lift = LinearGradient(colors: [palette.raised, palette.raisedEnd], startPoint: .top, endPoint: .bottom)
        ZStack(alignment: .top) {
            ForEach(Array(look.soft.raised.filter { !$0.inset }.enumerated()), id: \.offset) { _, layer in
                let base = shape.inset(by: CGFloat(-layer.spread))
                if layer.blur == 0 {
                    base.fill(layer.color)
                } else {
                    base.fill(palette.raisedEnd)
                        .shadow(color: layer.color, radius: CGFloat(layer.blur) / 2, y: CGFloat(layer.y))
                }
            }
            shape.fill(lift)
            ForEach(Array(look.soft.raised.filter(\.inset).enumerated()), id: \.offset) { _, layer in
                TopEdge(radius: radius, depth: CGFloat(layer.y)).fill(layer.color).frame(maxHeight: radius * 4)
            }
        }
    }
}

/// The lit line inside the top of a card. An inner shadow on the fill needs one bitmap as tall as the card, and past
/// 8192 pixels, about 40 rows, the system keeps the old one or draws none.
private struct TopEdge: Shape {
    let radius: CGFloat
    let depth: CGFloat

    nonisolated func path(in rect: CGRect) -> Path {
        let edge = Path(roundedRect: rect, cornerRadius: radius, style: .continuous)
        return edge.subtracting(edge.offsetBy(dx: 0, dy: depth))
    }
}

internal struct ScaledText: ViewModifier {
    private static let cap = DynamicTypeSize.xxxLarge
    private static let points = Dictionary(
        uniqueKeysWithValues: zip(
            DynamicTypeSize.allCases,
            [14, 15, 16, 17, 19, 21, 23, 28, 33, 40, 47, 53] as [CGFloat]
        )
    )
    @Environment(\.dynamicTypeSize) private var dynamicType
    internal let size: CGFloat
    internal let weight: Font.Weight
    internal let design: Font.Design

    private var scale: CGFloat {
        let base = Self.points[.large] ?? 17
        return (Self.points[min(dynamicType, Self.cap)] ?? base) / base
    }

    internal func body(content: Content) -> some View {
        content.font(.system(size: size * scale, weight: weight, design: design))
    }
}

internal struct SurfaceModifier: ViewModifier {
    internal let look: Look
    internal let radius: CGFloat
    internal let interactive: Bool

    internal func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: look.radius(radius))
        if look.still {
            content.background(stillGlass(shape)).overlay(stillRim(shape))
        } else {
            content.glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        }
    }

    private func stillGlass(_ shape: RoundedRectangle) -> some View {
        let dark = look.palette.dark
        return shape.fill(dark ? Color.white.opacity(0.08) : Color.white.opacity(0.68))
            .shadow(color: .black.opacity(dark ? 0.30 : 0.08), radius: 8, y: 3)
    }

    private func stillRim(_ shape: RoundedRectangle) -> some View {
        let colors = [Color.white.opacity(look.palette.dark ? 0.25 : 0.85), Color.white.opacity(0.04)]
        return shape.strokeBorder(
            LinearGradient(colors: colors, startPoint: .topLeading, endPoint: .bottomTrailing),
            lineWidth: 1
        )
    }
}

/// Full-bleed background matching the active colour scheme.
internal struct Backdrop: View {
    @Environment(\.look) private var look

    internal var body: some View {
        look.palette.background.ignoresSafeArea()
    }
}

/// Compact pill badge used for stages, roles, verdicts, and blockers.
internal struct TagBadge: View {
    @Environment(\.look) private var look
    let text: String
    var tone: Tone = .neutral
    var filled: Bool = false

    internal var body: some View {
        let tint = tone.color(in: look.palette)
        let shape = RoundedRectangle(cornerRadius: look.radius(6))
        Text(text)
            .font(.caption.weight(.medium))
            .lineLimit(1)
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .foregroundStyle(filled ? look.palette.background : tint)
            .background(filled ? tint : look.palette.card, in: shape)
    }
}
