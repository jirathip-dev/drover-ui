// Colour schemes (all 16 Web UI themes), look modes (Liquid Glass, Terminal, Scene), and pack vocabularies.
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

/// All 16 colour schemes shipped in `dist/schemes/*.json`.
public enum SchemeID: String, Sendable, CaseIterable, Identifiable, Codable {
    case cleanDark = "clean-dark"
    case cleanLight = "clean-light"
    case farmDark = "farm"
    case farmLight = "farm-light"
    case bushDark = "bush-dark"
    case bushLight = "bush-light"
    case gardenDark = "garden-dark"
    case gardenLight = "garden-light"
    case kitchenDark = "kitchen"
    case kitchenLight = "kitchen-light"
    case githubDark = "github-dark"
    case dracula = "dracula"
    case gruvbox = "gruvbox"
    case nord = "nord"
    case solarizedDark = "solarized-dark"
    case paper = "paper"

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .cleanDark: "Clean Dark"
        case .cleanLight: "Clean Light"
        case .farmDark: "Farm Dark"
        case .farmLight: "Farm Light"
        case .bushDark: "Bush Dark"
        case .bushLight: "Bush Light"
        case .gardenDark: "Garden Dark"
        case .gardenLight: "Garden Light"
        case .kitchenDark: "Kitchen Dark"
        case .kitchenLight: "Kitchen Light"
        case .githubDark: "GitHub Dark"
        case .dracula: "Dracula"
        case .gruvbox: "Gruvbox"
        case .nord: "Nord"
        case .solarizedDark: "Solarized Dark"
        case .paper: "Paper"
        }
    }

    public var palette: Palette {
        switch self {
        case .cleanDark:
            .make(bg: 0x161616, card: 0x1f1f1f, edge: 0x3a3a3a, line: 0x2a2a2a, fg: 0xececec, mute: 0xa3a3a3,
                  lead: 0xececec, link: 0x8ab4f8, g: 0x769672, a: 0xc5a370, r: 0xbb776e, p: 0xa295bb, c: 0x6da1a5, dark: true)
        case .cleanLight:
            .make(bg: 0xf6f6f6, card: 0xffffff, edge: 0xd0d0d0, line: 0xe4e4e4, fg: 0x1c1c1c, mute: 0x5e5e5e,
                  lead: 0x1c1c1c, link: 0x1d4ed8, g: 0x547850, a: 0x927236, r: 0xa75953, p: 0x74678e, c: 0x3c797d, dark: false)
        case .farmDark:
            .make(bg: 0x0f1a13, card: 0x1d1a12, edge: 0x3b3a27, line: 0x26301f, fg: 0xece4cc, mute: 0xa3a68a,
                  lead: 0xecdba6, link: 0x7cc4f0, g: 0x7fd06a, a: 0xf29b4b, r: 0xff7d6e, p: 0xc7a4ff, c: 0x5fd0c4, dark: true)
        case .farmLight:
            .make(bg: 0xf5efda, card: 0xebe2c4, edge: 0xcbbd90, line: 0xe0d6b4, fg: 0x29251a, mute: 0x5c573f,
                  lead: 0x6b3410, link: 0x1f639b, g: 0x2a6d1c, a: 0x7a5f00, r: 0xb81d3c, p: 0x7a4aa8, c: 0x1c6e70, dark: false)
        case .bushDark:
            .make(bg: 0x14152b, card: 0x1f2040, edge: 0x3b3b66, line: 0x272848, fg: 0xf0e6d2, mute: 0xaaa3bd,
                  lead: 0xe89a4c, link: 0xa9c4f0, g: 0x86c96e, a: 0xf3dc6a, r: 0xff6f8e, p: 0xc6a3ec, c: 0x6fcac0, dark: true)
        case .bushLight:
            .make(bg: 0xf5ecd8, card: 0xebdfc4, edge: 0xcdbb94, line: 0xe0d2b4, fg: 0x2b2118, mute: 0x5d4e3b,
                  lead: 0x983815, link: 0x3a5a8c, g: 0x386826, a: 0x765700, r: 0xa3134d, p: 0x74488f, c: 0x256a63, dark: false)
        case .gardenDark:
            .make(bg: 0x181c15, card: 0x24231b, edge: 0x463f2c, line: 0x2b2e23, fg: 0xece4cf, mute: 0xa7a28a,
                  lead: 0xeda055, link: 0x93c9c0, g: 0x74c760, a: 0xf5df63, r: 0xff6f7a, p: 0xc9a2e8, c: 0x66c8bd, dark: true)
        case .gardenLight:
            .make(bg: 0xf7f2e6, card: 0xeee6d3, edge: 0xd3c6a6, line: 0xe3d9c2, fg: 0x2a2b22, mute: 0x5b5a49,
                  lead: 0x9a3f1a, link: 0x1f6470, g: 0x33721c, a: 0x7a5f00, r: 0xa8164f, p: 0x7b4a9e, c: 0x1d6a6d, dark: false)
        case .kitchenDark:
            .make(bg: 0x1a1816, card: 0x24201c, edge: 0x4a3f2e, line: 0x2e2a26, fg: 0xefe3cb, mute: 0xa89a87,
                  lead: 0xe89a62, link: 0xc4a88f, g: 0x6cc96e, a: 0xf4d24e, r: 0xff5c84, p: 0xd39ad0, c: 0x62c9c0, dark: true)
        case .kitchenLight:
            .make(bg: 0xf8f5f0, card: 0xeee8df, edge: 0xd2c4ae, line: 0xe6ddd0, fg: 0x2a2420, mute: 0x5e554b,
                  lead: 0x94431a, link: 0x3f5878, g: 0x2a7030, a: 0x7d6400, r: 0xb8174f, p: 0x8a4a88, c: 0x1b6e68, dark: false)
        case .githubDark:
            .make(bg: 0x0d1117, card: 0x161b22, edge: 0x30363d, line: 0x21262d, fg: 0xc9d1d9, mute: 0x8b949e,
                  lead: 0x58a6ff, link: 0x58a6ff, g: 0x3fb950, a: 0xd29922, r: 0xf85149, p: 0xbc8cff, c: 0x39c5cf, dark: true)
        case .dracula:
            .make(bg: 0x282a36, card: 0x303341, edge: 0x44475a, line: 0x343746, fg: 0xf8f8f2, mute: 0xa9b1d6,
                  lead: 0xbd93f9, link: 0x8be9fd, g: 0x50fa7b, a: 0xffb86c, r: 0xff5555, p: 0xff79c6, c: 0x8be9fd, dark: true)
        case .gruvbox:
            .make(bg: 0x282828, card: 0x32302f, edge: 0x504945, line: 0x3c3836, fg: 0xebdbb2, mute: 0xad9e88,
                  lead: 0x83a598, link: 0x83a598, g: 0x8fbf5a, a: 0xfabd2f, r: 0xfb4934, p: 0xd3869b, c: 0x8ec07c, dark: true)
        case .nord:
            .make(bg: 0x2e3440, card: 0x3b4252, edge: 0x4c566a, line: 0x3b4252, fg: 0xe5e9f0, mute: 0xa7b1c2,
                  lead: 0x88c0d0, link: 0x8fb4d8, g: 0x9ccc8c, a: 0xebcb8b, r: 0xff6b76, p: 0xc8a6c8, c: 0x8fbcbb, dark: true)
        case .solarizedDark:
            .make(bg: 0x002b36, card: 0x073642, edge: 0x2a4d57, line: 0x0a3a46, fg: 0x93a1a1, mute: 0x8e9d9f,
                  lead: 0x4fa1db, link: 0x4fa1db, g: 0x74b041, a: 0xc99a1a, r: 0xdf4341, p: 0x9195d3, c: 0x3eaaa2, dark: true)
        case .paper:
            .make(bg: 0xfbf8f1, card: 0xf3eee2, edge: 0xd8d0bf, line: 0xe7e0d0, fg: 0x24292f, mute: 0x5b616a,
                  lead: 0x0b5cad, link: 0x0b5cad, g: 0x197b35, a: 0x8a5a00, r: 0xc4202b, p: 0x7c4dcf, c: 0x0b7480, dark: false)
        }
    }
}

/// Visual surface style: Liquid Glass (iOS 26), Terminal (monospace ruled), or Scene (warm tactile).
public enum LookMode: String, Sendable, CaseIterable, Identifiable, Codable {
    case modern
    case terminal
    case scene

    public var id: String { rawValue }
    public var label: String {
        switch self {
        case .modern: "Liquid Glass"
        case .terminal: "Terminal"
        case .scene: "Scene"
        }
    }
}

/// Authentic theme pack vocabulary matching `dist/packs/*`.
public enum PackID: String, Sendable, CaseIterable, Identifiable, Codable {
    case farm
    case bush
    case garden
    case kitchen
    case terminal

    public var id: String { rawValue }
    public var label: String { rawValue.prefix(1).uppercased() + rawValue.dropFirst() }

    public var activeWord: String {
        switch self {
        case .farm: "on the trail"
        case .bush: "on the move"
        case .garden: "being tended"
        case .kitchen: "on the line"
        case .terminal: "running"
        }
    }

    public var idleWord: String {
        switch self {
        case .farm: "grazing"
        case .bush: "having a kip"
        case .garden: "resting"
        case .kitchen: "standing by"
        case .terminal: "idle"
        }
    }

    public var barnTitle: String {
        switch self {
        case .farm: "Limits & Barn"
        case .bush: "Limits & Camp"
        case .garden: "Limits & Shed"
        case .kitchen: "Limits & Pantry"
        case .terminal: "Limits & Quota"
        }
    }

    public var laneIcon: String {
        switch self {
        case .farm: "hare.fill"
        case .bush: "pawprint.fill"
        case .garden: "leaf.fill"
        case .kitchen: "flame.fill"
        case .terminal: "terminal.fill"
        }
    }
}

/// Environment look bundle read by all views.
public struct Look: Sendable {
    public var scheme: SchemeID
    public var mode: LookMode
    public var pack: PackID
    public var still: Bool

    public init(scheme: SchemeID = .cleanDark, mode: LookMode = .modern, pack: PackID = .farm, still: Bool = false) {
        self.scheme = scheme
        self.mode = mode
        self.pack = pack
        self.still = still
    }

    public var palette: Palette { scheme.palette }
    public var design: Font.Design { mode == .terminal ? .monospaced : .default }
    public var preferredColorScheme: ColorScheme { palette.dark ? .dark : .light }

    public var cardFill: Color {
        mode == .scene ? (palette.dark ? .hex(0x2b2418) : .hex(0xf4ead5)) : palette.card
    }

    public var cardEdge: Color {
        mode == .scene ? .hex(0x8b5a2b) : palette.edge
    }

    public func radius(_ value: CGFloat) -> CGFloat {
        mode == .terminal ? 0 : value
    }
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
