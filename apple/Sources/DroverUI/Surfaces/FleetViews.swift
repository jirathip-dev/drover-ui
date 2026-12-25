// Widget and Live Activity faces over what Rust prepared: still pets, stage icons and one amber number.
import DroverFFI
import SwiftUI
import WidgetKit

extension FfiFleetGlance {
    /// Numbers and pets for a widget preview, before the app has shared a board.
    public static func sample(now: Date = .now) -> FfiFleetGlance {
        let counters = FfiFleetCounters(openAsks: 1, activeLanes: 3, checking: 1, alerts: 0)
        var glance = fleetWatchGlance(path: nil, counters: counters, now: Int64(now.timeIntervalSince1970))
        let stages: [(String, FfiAct, FfiIcon, FfiTone)] = [
            ("sheepdog", .waiting, .alert, .need), ("horse", .working, .code, .blue), ("drop", .reviewing, .review, .purple),
        ]
        glance.lanes = stages.map { id, act, icon, tone in
            FfiFleetPet(picture: FfiPicture(id: id, sheet: nil), row: petPose(act: act, moving: false, ms: 0).row,
                        icon: icon, tone: tone, label: "")
        }
        glance.more = 0
        return glance
    }
}

extension View {
    /// The board's Light or Dark colours, following the system the way widgets must.
    public func fleetLook() -> some View { modifier(FleetLook()) }
}

private struct FleetLook: ViewModifier {
    @Environment(\.colorScheme) private var scheme

    func body(content: Content) -> some View {
        content.environment(\.look, Look(scheme: scheme == .dark ? .cleanDark : .cleanLight))
    }
}

/// When the numbers were read, in red once they are too old to trust.
private struct FleetAge: View {
    @Environment(\.look) private var look
    let glance: FfiFleetGlance

    var body: some View {
        let date = Date(timeIntervalSince1970: TimeInterval(glance.updatedAt))
        Text("\(date, style: .relative) ago")
            .font(.caption2)
            .foregroundStyle(glance.stale ? look.palette.red : look.palette.mute)
            .lineLimit(1)
            .accessibilityLabel("Updated \(date.formatted(.relative(presentation: .named)))")
    }
}

/// The still pictures the app keeps for widgets. A preview has no shared file and draws the pets of the app itself.
private struct FleetPicture: View {
    let pet: FfiFleetPet
    let path: String?
    let height: CGFloat

    var body: some View {
        Color.clear.frame(width: height * PetSlot.size.width / PetSlot.size.height, height: height).overlay {
            if let image {
                Image(decorative: image, scale: 1).resizable().interpolation(.high)
                    .widgetAccentedRenderingMode(.fullColor)
            }
        }
        .accessibilityHidden(true)
    }

    private var image: CGImage? {
        guard let png, let source = CGImageSourceCreateWithData(png as CFData, nil) else { return nil }
        return CGImageSourceCreateImageAtIndex(source, 0, nil)
    }

    private var png: Data? {
        guard let path else {
            let acts = [FfiAct.waiting, .working, .reviewing].filter { petPose(act: $0, moving: false, ms: 0).row == pet.row }
            return PetArt(data: builtInPet(id: pet.picture.id), acts: acts)?.still(row: pet.row)
        }
        return fleetPicture(path: path, picture: pet.picture, row: pet.row)
            ?? fleetPicture(path: path, picture: pet.picture.own, row: pet.row)
    }
}

/// Still pets, each over the icon of its stage, then how many lanes are not shown.
private struct FleetPets: View {
    @Environment(\.look) private var look
    let glance: FfiFleetGlance
    let path: String?
    let limit: Int
    var height = PetSlot.size.height
    var wide = false

    var body: some View {
        let shown = Array(glance.lanes.prefix(limit).enumerated())
        let more = glance.more + UInt64(glance.lanes.count - shown.count)
        if !shown.isEmpty {
            HStack(spacing: 0) {
                ForEach(shown, id: \.offset) { _, pet in
                    VStack(spacing: 2) {
                        FleetPicture(pet: pet, path: path, height: height)
                        Image(systemName: pet.icon.symbol)
                            .font(.system(size: height / 3, weight: .medium))
                            .foregroundStyle(pet.tone.color(look.palette))
                            .frame(height: height / 2.6)
                    }
                    .frame(maxWidth: wide ? .infinity : nil)
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(verbatim: pet.label))
                }
                if more > 0 {
                    Text(verbatim: "+\(more)").font(.caption.weight(.medium)).monospacedDigit()
                        .foregroundStyle(look.palette.mute).fixedSize()
                        .padding(.leading, 2)
                        .frame(maxWidth: wide ? .infinity : nil)
                        .accessibilityLabel("\(more) more lanes")
                }
            }
        }
    }
}

/// The amber number when something needs the owner, else one calm line.
private struct FleetVerdict: View {
    @Environment(\.look) private var look
    let glance: FfiFleetGlance
    var font = Font.title2

    var body: some View {
        if glance.needs > 0 {
            HStack(spacing: Metrics.inline) {
                FleetNeeds(needs: glance.needs, label: glance.headline).font(font.weight(.semibold))
                if let warnings = glance.warnings {
                    Text(verbatim: warnings).font(.caption).foregroundStyle(look.palette.red)
                }
            }
            .lineLimit(1)
            .minimumScaleFactor(0.7)
        } else {
            Text(verbatim: glance.headline)
                .font(.headline)
                .foregroundStyle(glance.counters.alerts > 0 ? look.palette.red : look.palette.foreground)
                .lineLimit(2)
                .minimumScaleFactor(0.8)
                .widgetAccentable()
        }
    }
}

/// How many things need the owner. Amber says nothing else.
public struct FleetNeeds: View {
    @Environment(\.look) private var look
    let needs: UInt64
    let label: String

    public var body: some View {
        HStack(spacing: 4) {
            Image(systemName: FfiIcon.alert.symbol)
            Text(verbatim: "\(needs)").monospacedDigit()
        }
        .foregroundStyle(look.palette.need)
        .widgetAccentable()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: label))
    }
}

/// Shown until the app has connected and shared a board.
private struct FleetEmpty: View {
    @Environment(\.look) private var look

    var body: some View {
        Text("Open Drover to connect")
            .font(.caption)
            .foregroundStyle(look.palette.mute)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// Home Screen widget. `path` is the shared file whose pictures it shows, or `nil` in a preview.
public struct FleetHome: View {
    let glance: FfiFleetGlance?
    let path: String?
    let wide: Bool

    public init(glance: FfiFleetGlance?, path: String?, wide: Bool) {
        self.glance = glance
        self.path = path
        self.wide = wide
    }

    public var body: some View {
        if let glance {
            VStack(alignment: .leading, spacing: 4) {
                if wide {
                    HStack(alignment: .firstTextBaseline) {
                        FleetVerdict(glance: glance)
                        Spacer(minLength: Metrics.inline)
                        FleetAge(glance: glance)
                    }
                } else {
                    FleetVerdict(glance: glance)
                }
                Spacer(minLength: 0)
                FleetPets(glance: glance, path: path, limit: wide ? 6 : 3, height: wide ? 44 : 32, wide: wide)
                if !wide {
                    Spacer(minLength: 0)
                    FleetAge(glance: glance)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        } else {
            FleetEmpty()
        }
    }
}

/// Lock Screen accessory shapes.
public enum FleetAccessoryShape: Sendable {
    case inline, circular, rectangular
}

/// Lock Screen accessory. Old numbers stay, with their age.
public struct FleetAccessory: View {
    let glance: FfiFleetGlance?
    let path: String?
    let shape: FleetAccessoryShape

    public init(glance: FfiFleetGlance?, path: String?, shape: FleetAccessoryShape) {
        self.glance = glance
        self.path = path
        self.shape = shape
    }

    public var body: some View {
        switch shape {
        case .inline:
            Text(verbatim: text)
        case .circular:
            VStack(spacing: 0) {
                if let glance { circle(glance) } else { Image(systemName: "clock.badge.questionmark").font(.title3) }
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(Text(verbatim: text))
        case .rectangular:
            VStack(alignment: .leading, spacing: 1) {
                Text(verbatim: text).font(.headline).widgetAccentable()
                if let glance { FleetPets(glance: glance, path: path, limit: 4, height: 26) }
            }
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    @ViewBuilder private func circle(_ glance: FfiFleetGlance) -> some View {
        if glance.stale {
            Text(verbatim: glance.age).font(.caption2).monospacedDigit()
        } else if let pet = glance.lanes.first {
            FleetPicture(pet: pet, path: path, height: 28)
        }
        if glance.needs > 0 {
            FleetNeeds(needs: glance.needs, label: glance.headline).font(.caption.weight(.semibold))
        } else {
            Image(systemName: (glance.lanes.first?.icon ?? .tick).symbol).font(.caption.weight(.semibold))
        }
    }

    private var text: String {
        guard let glance else { return "Not connected" }
        return glance.stale ? "\(glance.headline) · \(glance.age) ago" : glance.headline
    }
}

/// Live Activity face for the Lock Screen and the expanded island.
public struct FleetWatchCard: View {
    @Environment(\.look) private var look
    let glance: FfiFleetGlance
    let path: String?
    let old: Bool

    public init(glance: FfiFleetGlance, path: String?, old: Bool) {
        self.glance = glance
        self.path = path
        self.old = old
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Metrics.row) {
            HStack(alignment: .firstTextBaseline) {
                FleetVerdict(glance: glance)
                Spacer(minLength: Metrics.inline)
                if old { Text("Not updating").font(.caption).foregroundStyle(look.palette.red) }
                if glance.keepsBoard { FleetAge(glance: glance) }
            }
            FleetPets(glance: glance, path: path, limit: 6, wide: true)
        }
        .foregroundStyle(look.palette.foreground)
    }
}

/// The closed island: one pet on the left, and on the right the amber number or the stage of that pet.
public struct FleetIsland: View {
    public enum Side: Sendable { case leading, trailing, alone }

    @Environment(\.look) private var look
    let glance: FfiFleetGlance
    let path: String?
    let side: Side

    public init(glance: FfiFleetGlance, path: String?, side: Side) {
        self.glance = glance
        self.path = path
        self.side = side
    }

    public var body: some View {
        let pet = glance.lanes.first
        if side != .leading, glance.needs > 0 {
            Text(verbatim: "\(glance.needs)").fontWeight(.semibold).monospacedDigit().foregroundStyle(look.palette.need)
                .accessibilityLabel(Text(verbatim: glance.headline))
        } else if side != .trailing, let pet {
            FleetPicture(pet: pet, path: path, height: 24)
        } else {
            let icon = side == .leading ? FfiIcon.fleet : pet?.icon ?? .tick
            Image(systemName: icon.symbol)
                .foregroundStyle(side == .leading ? look.palette.foreground : (pet?.tone ?? .muted).color(look.palette))
                .accessibilityLabel(Text(verbatim: glance.headline))
        }
    }
}
