// Liquid Glass surfaces (iOS 26), Dynamic Type helpers, and semantic tone badges.
import DroverFFI
import SwiftUI

/// Semantic status tone mapped onto the active palette.
public enum Tone: Sendable, Equatable {
    case neutral, good, warn, bad, accent, purple, cyan

    public func color(in palette: Palette) -> Color {
        switch self {
        case .neutral: palette.mute
        case .good: palette.green
        case .warn: palette.amber
        case .bad: palette.red
        case .accent: palette.link
        case .purple: palette.purple
        case .cyan: palette.cyan
        }
    }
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

    /// Flat hairline-bordered card for dense tabular lists and sheets.
    internal func panelCard(_ look: Look, radius: CGFloat = 14) -> some View {
        let shape = RoundedRectangle(cornerRadius: look.radius(radius))
        return background(look.cardFill, in: shape)
            .overlay(shape.strokeBorder(look.cardEdge, lineWidth: 1))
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
        switch look.mode {
        case .modern where !look.still:
            content.glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
        case .modern:
            content.background(stillGlass(shape)).overlay(stillRim(shape))
        case .terminal:
            content.background(look.palette.background)
                .overlay(shape.strokeBorder(look.palette.edge, lineWidth: 1))
        case .scene:
            content.background(look.cardFill, in: shape)
                .overlay(shape.strokeBorder(look.cardEdge, lineWidth: 1.5))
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
            .font(.system(size: 11, weight: .semibold, design: .monospaced))
            .lineLimit(1)
            .padding(.horizontal, 7)
            .padding(.vertical, 3)
            .foregroundStyle(filled ? look.palette.background : tint)
            .background(filled ? tint : tint.opacity(0.14), in: shape)
            .overlay(shape.strokeBorder(tint.opacity(filled ? 0 : 0.45), lineWidth: 1))
    }
}

extension FfiIssueStage {
    public var label: String {
        switch self {
        case .queued: "queued"
        case .spike: "spike"
        case .design: "design"
        case .architect: "architect"
        case .impl: "impl"
        case .checking: "checking"
        case .review: "review"
        case .verify: "verify"
        case .fix: "fix"
        case .readyToMerge: "ready"
        case .merged: "merged"
        case .waitingAsk: "waiting ask"
        case .parked: "parked"
        case .closed: "closed"
        case .unknown: "unknown"
        }
    }

    public var tone: Tone {
        switch self {
        case .queued: .neutral
        case .spike, .design, .architect: .purple
        case .impl, .fix: .accent
        case .checking, .verify: .cyan
        case .review, .waitingAsk: .warn
        case .readyToMerge, .merged: .good
        case .parked, .closed, .unknown: .neutral
        }
    }
}
