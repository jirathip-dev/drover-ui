// Shared Light and Dark colours.
import SwiftUI

/// One colour scheme's semantic tokens, mirroring `dist/schemes/*.json`.
public struct Palette: Sendable, Hashable {
    public var background: Color
    public var card: Color
    public var edge: Color
    public var line: Color
    public var foreground: Color
    public var mute: Color
    public var lead: Color
    public var link: Color
    public var green: Color
    public var amber: Color
    public var red: Color
    public var purple: Color
    public var cyan: Color
    public var dark: Bool

    public init(
        background: Color, card: Color, edge: Color, line: Color,
        foreground: Color, mute: Color, lead: Color, link: Color,
        green: Color, amber: Color, red: Color, purple: Color, cyan: Color, dark: Bool
    ) {
        self.background = background
        self.card = card
        self.edge = edge
        self.line = line
        self.foreground = foreground
        self.mute = mute
        self.lead = lead
        self.link = link
        self.green = green
        self.amber = amber
        self.red = red
        self.purple = purple
        self.cyan = cyan
        self.dark = dark
    }

    internal static func make(
        bg: UInt32, card: UInt32, edge: UInt32, line: UInt32,
        fg: UInt32, mute: UInt32, lead: UInt32, link: UInt32,
        g: UInt32, a: UInt32, r: UInt32, p: UInt32, c: UInt32, dark: Bool
    ) -> Palette {
        Palette(
            background: .hex(bg), card: .hex(card), edge: .hex(edge), line: .hex(line),
            foreground: .hex(fg), mute: .hex(mute), lead: .hex(lead), link: .hex(link),
            green: .hex(g), amber: .hex(a), red: .hex(r), purple: .hex(p), cyan: .hex(c), dark: dark
        )
    }
}

extension Color {
    internal static func hex(_ value: UInt32) -> Color {
        Color(
            red: Double((value >> 16) & 0xff) / 255.0,
            green: Double((value >> 8) & 0xff) / 255.0,
            blue: Double(value & 0xff) / 255.0
        )
    }
}

public enum SchemeID: String, Sendable, CaseIterable, Identifiable, Codable {
    case cleanDark = "clean-dark"
    case cleanLight = "clean-light"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .cleanDark: "Clean Dark"
        case .cleanLight: "Clean Light"
        }
    }

    public var palette: Palette {
        switch self {
        case .cleanDark:
            .make(bg: 0x191b1e, card: 0x22262b, edge: 0x474d55, line: 0x363a40, fg: 0xf1f2f3, mute: 0xa6afb8,
                  lead: 0xf1f2f3, link: 0x8bbcff, g: 0x86d0a2, a: 0xebbd7d, r: 0xfb998e, p: 0xbbaafa, c: 0x76c6c8, dark: true)
        case .cleanLight:
            .make(bg: 0xfdfdfe, card: 0xf2f4f7, edge: 0xcad3dd, line: 0xdce2e7, fg: 0x1c222b, mute: 0x55616d,
                  lead: 0x1c222b, link: 0x205db1, g: 0x186a41, a: 0x8c5209, r: 0xb4352f, p: 0x694bae, c: 0x00696d, dark: false)
        }
    }

    static func migrated(_ value: String) -> SchemeID {
        value == "paper" || value.hasSuffix("-light") ? .cleanLight : .cleanDark
    }
}

public struct Look: Sendable {
    public var scheme: SchemeID
    public var still: Bool

    public init(scheme: SchemeID = .cleanDark, still: Bool = false) {
        self.scheme = scheme
        self.still = still
    }

    public var palette: Palette { scheme.palette }
    public var design: Font.Design { .default }
    public var preferredColorScheme: ColorScheme { palette.dark ? .dark : .light }
    public var cardFill: Color { palette.card }
    public var cardEdge: Color { palette.edge }
    public func radius(_ value: CGFloat) -> CGFloat { value }
}

private struct LookKey: EnvironmentKey {
    static let defaultValue = Look()
}

extension EnvironmentValues {
    public var look: Look {
        get { self[LookKey.self] }
        set { self[LookKey.self] = newValue }
    }
}
