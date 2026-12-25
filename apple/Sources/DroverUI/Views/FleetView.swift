import DroverFFI
import SwiftUI

/// The first screen: a pet for each working lane, then whether anything needs the owner.
struct FleetView: View {
    private static let widest: CGFloat = 400
    @Environment(\.look) private var look
    @Environment(\.accessibilityReduceMotion) private var reduce
    @Environment(\.scenePhase) private var phase
    @Environment(\.openURL) private var openURL
    @Bindable var model: BoardModel

    var body: some View {
        let screen = model.overview
        let pictures = Set(screen.lanes.map(\.picture) + screen.items.map(\.picture))
        ScrollView {
            TimelineView(.periodic(from: .now, by: 3)) { tick in
                let fresh = model.fresh(at: tick.date)
                let moving = fresh && !reduce && phase == .active && !look.still && model.selectedTab == .fleet
                VStack(spacing: 0) {
                    if let quiet = screen.quiet {
                        Text(verbatim: quiet).font(.subheadline).foregroundStyle(look.palette.mute)
                    } else {
                        herd(screen, moving: moving)
                    }
                    verdict(overviewHeadline(screen: screen, fresh: fresh, connection: model.boardState.connection,
                                             now: model.isDemoMode ? model.referenceNow : Int64(tick.date.timeIntervalSince1970)))
                    if !screen.items.isEmpty {
                        VStack(spacing: 0) {
                            ForEach(screen.items, id: \.id) { row in
                                let actions = model.actions(for: row)
                                need(row, last: row.id == screen.items.last?.id, moving: moving)
                                    .modifier(RowSwipe(actions: actions, model: model))
                                    .contextMenu { RowActionButtons(actions: actions, model: model) }
                            }
                        }
                        .softCard(look)
                    }
                }
                .frame(maxWidth: .infinity)
            }
            .padding(.top, 26)
            .padding(.bottom, 28)
            .padding(.horizontal, Metrics.sheet)
        }
        .scrollEdgeEffectStyle(.soft, for: .all)
        .modifier(RowSwipePage())
        .background(Backdrop())
        .refreshable { await model.refresh() }
        .pets(pictures, from: model)
    }

    private func verdict(_ line: FfiHeadline) -> some View {
        VStack(spacing: 4) {
            Text(verbatim: line.title).font(.title.weight(.semibold)).foregroundStyle(look.palette.foreground)
            if !line.detail.isEmpty {
                Text(verbatim: line.detail).font(.subheadline).foregroundStyle(look.palette.mute)
            }
        }
        .multilineTextAlignment(.center)
        .padding(.top, 18).padding(.bottom, 22)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }

    private func herd(_ screen: FfiOverview, moving: Bool) -> some View {
        let columns = max(1, Int(screen.columns))
        let cells = screen.lanes.count + (screen.more > 0 ? 1 : 0)
        let rows = stride(from: 0, to: cells, by: columns).map { $0..<min($0 + columns, cells) }
        let height = CGFloat(screen.rowHeight)
        return GeometryReader { space in
            VStack(spacing: 0) {
                ForEach(rows, id: \.lowerBound) { row in
                    HStack(spacing: 0) {
                        ForEach(row, id: \.self) { index in
                            Group {
                                if index < screen.lanes.count {
                                    pet(screen.lanes[index], size: CGFloat(screen.petSize), moving: moving)
                                } else {
                                    rest(screen.more)
                                }
                            }
                            .frame(width: space.size.width / CGFloat(columns), height: height)
                        }
                    }
                    .frame(maxWidth: .infinity)
                }
            }
        }
        .frame(height: height * CGFloat(rows.count))
        .frame(maxWidth: Self.widest)
    }

    private func rest(_ more: UInt64) -> some View {
        Button {
            model.haptics.binding($model.selectedTab, plays: .tabChanged).wrappedValue = .lanes
        } label: {
            Text("+\(more)").font(.body.monospacedDigit()).foregroundStyle(look.palette.mute)
                .frame(maxWidth: .infinity, maxHeight: .infinity).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel("\(more) more lanes")
    }

    private func pet(_ pet: FfiLanePet, size: CGFloat, moving: Bool) -> some View {
        let shade = Color.black.opacity(look.palette.dark ? 0.5 : 0.16)
        return Button { _ = model.open(.lane(name: pet.lane)) } label: {
            ZStack(alignment: .bottom) {
                EllipticalGradient(colors: [shade, .clear])
                    .frame(width: size * 1.04, height: size * 0.28).offset(y: size * 0.17)
                if pet.needs {
                    EllipticalGradient(colors: [look.palette.need.opacity(0.3), .clear])
                        .frame(width: size * 1.42, height: size * 1.42).offset(y: size * 0.33)
                }
                Portrait(art: model.art(for: pet.picture), act: pet.act, moving: moving && pet.moving,
                         offset: pet.offsetMs, size: size)
                if pet.needs {
                    Text(verbatim: "?").font(.system(size: size * 0.46, weight: .heavy, design: .rounded))
                        .foregroundStyle(look.palette.need).fixedSize()
                        .frame(height: size * 0.46).offset(x: size * 0.58, y: size * -0.68)
                }
            }
            .padding(.bottom, size * 0.25)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .bottom)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .offset(y: CGFloat(pet.lift))
        .accessibilityLabel(Text(verbatim: pet.spoken))
    }

    @ViewBuilder private func need(_ row: FfiNeedRow, last: Bool, moving: Bool) -> some View {
        let content = HStack(alignment: .top, spacing: Metrics.inline) {
            Portrait(art: model.art(for: row.picture), act: .waiting, moving: moving, offset: 0, size: PetSlot.pet)
                .padding(.bottom, PetSlot.ground)
                .frame(width: PetSlot.size.width, height: PetSlot.size.height, alignment: .bottom)
            VStack(alignment: .leading, spacing: 6) {
                RowTitle(title: row.title, state: "", tone: look.palette.need, reference: row.reference)
                FieldLine {
                    Text(verbatim: row.state).foregroundStyle(look.palette.need)
                    if let pr = row.pr {
                        Label("PR #\(pr)", systemImage: FfiIcon.pull.symbol).foregroundStyle(look.palette.link)
                    }
                }
                .font(.footnote.weight(.medium))
            }
            VStack(alignment: .trailing, spacing: 4) {
                Image(systemName: FfiIcon.alert.symbol).font(.system(size: 18)).foregroundStyle(look.palette.need)
                    .accessibilityHidden(true)
                Text(Formatting.relativeAge(from: row.since, now: model.referenceNow))
                    .font(.caption).monospacedDigit().foregroundStyle(look.palette.mute)
            }
            .fixedSize()
        }
        .multilineTextAlignment(.leading)
        .padding(.vertical, Metrics.row)
        .overlay(alignment: .bottom) { if !last { RowRule() } }
        .contentShape(Rectangle())
        if row.opens == .nothing {
            content.accessibilityElement(children: .combine)
        } else {
            Button { if let link = model.open(row.opens) { openURL(link) } } label: { content }.buttonStyle(.plain)
        }
    }
}
