// Shared Light and Dark colours.
import DroverFFI
import SwiftUI

/// One colour scheme's semantic tokens, mirroring `dist/schemes/*.json`.
public struct Palette: Sendable, Hashable {
    public var background: Color
    public var card: Color
    public var raised: Color
    public var raisedEnd: Color
    public var edge: Color
    public var line: Color
    public var foreground: Color
    public var mute: Color
    public var lead: Color
    public var link: Color
    public var green: Color
    public var need: Color
    public var red: Color
    public var blue: Color
    public var pink: Color
    public var purple: Color
    public var cyan: Color
    public var dark: Bool

    public init(
        background: Color, card: Color, raised: Color, raisedEnd: Color, edge: Color, line: Color,
        foreground: Color, mute: Color, lead: Color, link: Color,
        green: Color, need: Color, red: Color, blue: Color, pink: Color, purple: Color, cyan: Color, dark: Bool
    ) {
        self.background = background
        self.card = card
        self.raised = raised
        self.raisedEnd = raisedEnd
        self.edge = edge
        self.line = line
        self.foreground = foreground
        self.mute = mute
        self.lead = lead
        self.link = link
        self.green = green
        self.need = need
        self.red = red
        self.blue = blue
        self.pink = pink
        self.purple = purple
        self.cyan = cyan
        self.dark = dark
    }

    internal static func make(
        bg: UInt32, card: UInt32, raised: UInt32, raisedEnd: UInt32, edge: UInt32, line: UInt32,
        fg: UInt32, mute: UInt32, lead: UInt32, link: UInt32,
        g: UInt32, a: UInt32, r: UInt32, b: UInt32, f: UInt32, p: UInt32, c: UInt32, dark: Bool
    ) -> Palette {
        Palette(
            background: .hex(bg), card: .hex(card), raised: .hex(raised), raisedEnd: .hex(raisedEnd), edge: .hex(edge), line: .hex(line),
            foreground: .hex(fg), mute: .hex(mute), lead: .hex(lead), link: .hex(link),
            green: .hex(g), need: .hex(a), red: .hex(r), blue: .hex(b), pink: .hex(f), purple: .hex(p), cyan: .hex(c), dark: dark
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
            .make(bg: 0x161616, card: 0x212121, raised: 0x262626, raisedEnd: 0x1f1f1f, edge: 0x4a4a4a, line: 0x2e2e2e, fg: 0xf4f4f4, mute: 0xa6a6a6,
                  lead: 0xf4f4f4, link: 0xc2cad3, g: 0x8fd09b, a: 0xf0b45c, r: 0xfb998e, b: 0x8ab8f2, f: 0xee9bc8, p: 0xb9a6f7, c: 0x6dd0c6, dark: true)
        case .cleanLight:
            .make(bg: 0xf6f5f4, card: 0xebeae9, raised: 0xffffff, raisedEnd: 0xfbfbfb, edge: 0xd2d2d2, line: 0xe6e6e6, fg: 0x1c1c1c, mute: 0x5c5c5c,
                  lead: 0x1c1c1c, link: 0x44525f, g: 0x2b7040, a: 0x94580d, r: 0xb4352f, b: 0x1f5fb0, f: 0xa8357c, p: 0x6846b8, c: 0x0b6b6b, dark: false)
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
    public var soft: FfiSoftLook { palette.dark ? Self.softDark : Self.softLight }
    public func radius(_ value: CGFloat) -> CGFloat { value }

    private static let softDark = softLook(dark: true)
    private static let softLight = softLook(dark: false)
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
