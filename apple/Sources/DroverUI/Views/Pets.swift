// Pets as every screen draws them: standing on the lower edge of their place, moving only while the board is live.
import DroverFFI
import SwiftUI

/// The space for a pet at the left of a row, in points.
enum PetSlot {
    static let size = CGSize(width: 38, height: 36)
    static let pet: CGFloat = 30
    static let ground: CGFloat = 3
    static let badge: CGFloat = 16
}

/// A pet as in its file, standing on the lower edge of a square of `size` points.
struct Portrait: View {
    @Environment(\.look) private var look
    let art: PetArt?
    let act: FfiAct
    let moving: Bool
    let offset: UInt64
    let size: CGFloat
    var mark: FfiMark?

    var body: some View {
        Color.clear.frame(width: size, height: size).overlay(alignment: .bottom) {
            if let art {
                let place = petPlace(stance: art.stance, size: Float(size))
                let edge = art.stance.dark && look.palette.dark ? Color.white.opacity(0.7) : .clear
                TimelineView(.animation(minimumInterval: 1 / 20, paused: !moving)) { clock in
                    let ms = moving ? UInt64(clock.date.timeIntervalSinceReferenceDate * 1000) + offset : 0
                    let pose = petPose(act: act, moving: moving, ms: ms, mark: mark)
                    if let cell = art.cell(pose) {
                        Image(decorative: cell, scale: 1).resizable().interpolation(.high)
                            .frame(width: CGFloat(place.width), height: CGFloat(place.height))
                            .shadow(color: edge, radius: 0.75)
                            .offset(y: CGFloat(place.below) - CGFloat(pose.hop) * size)
                    }
                }
                .fixedSize()
            }
        }
        .accessibilityHidden(true)
    }
}

/// The pet of the agent on a row, or Drover's own with a badge. Its space stays when there is none, so titles line up.
struct RowPet: View {
    @Environment(\.accessibilityReduceMotion) private var reduce
    @Environment(\.scenePhase) private var phase
    @Environment(\.look) private var look
    let model: BoardModel
    let pet: FfiRowPet?

    var body: some View {
        Color.clear.frame(width: PetSlot.size.width, height: PetSlot.size.height)
            .overlay(alignment: .bottom) {
                if let pet {
                    Group {
                        if pet.moving && !reduce && phase == .active && !look.still {
                            TimelineView(.periodic(from: .now, by: 3)) { tick in
                                portrait(pet, moving: model.fresh(at: tick.date))
                            }
                        } else {
                            portrait(pet, moving: false)
                        }
                    }
                    .padding(.bottom, PetSlot.ground)
                    .frame(width: PetSlot.size.width, height: PetSlot.size.height, alignment: .bottom)
                    .overlay(alignment: .bottomTrailing) { if let mark = pet.mark { badge(markLook(mark: mark)) } }
                    .help(Text(verbatim: pet.agent))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(Text(verbatim: pet.agent))
                    .accessibilityAddTraits(.isImage)
                }
            }
            .padding(.leading, -6)
            .padding(.vertical, -2)
    }

    private func portrait(_ pet: FfiRowPet, moving: Bool) -> some View {
        let dim = pet.mark.map { markLook(mark: $0).dim } ?? false
        return Portrait(art: model.art(for: pet.picture), act: pet.act, moving: moving, offset: 0, size: PetSlot.pet, mark: pet.mark)
            .saturation(dim ? 0.5 : 1).opacity(dim ? 0.55 : 1)
    }

    private func badge(_ mark: FfiMarkLook) -> some View {
        Image(systemName: mark.icon.symbol).resizable().scaledToFit().fontWeight(.bold)
            .foregroundStyle(mark.tone.color(look.palette))
            .frame(width: 11, height: 11).frame(width: PetSlot.badge, height: PetSlot.badge)
            .background(look.palette.raisedEnd, in: Circle())
            .offset(x: 3)
    }
}

extension View {
    /// Loads the pictures a screen shows, again when a missing one is worth another try.
    func pets(_ pictures: Set<FfiPicture>, from model: BoardModel) -> some View {
        task(id: PetNeeds(pictures: pictures, round: model.petRound)) { await model.loadPets(pictures) }
    }
}

private struct PetNeeds: Equatable {
    let pictures: Set<FfiPicture>
    let round: Int
}

extension BoardModel {
    func pet(for entry: FfiQueueEntry) -> FfiRowPet? {
        if let row = presentation(for: entry) { return row.pet }
        let lanes = snapshot.lanes.filter { $0.name == entry.lane || $0.repo == entry.repo && $0.issue == entry.issue }
        return queuePetSample(entry: entry, lanes: lanes)
    }

    func pet(for lane: FfiLaneInfo) -> FfiRowPet? {
        if let row = presentation(for: lane) { return row.pet }
        return rowPetSample(lane: lane)
    }

    var queuePictures: Set<FfiPicture> { Set(snapshot.queue.compactMap { pet(for: $0)?.picture }) }
    var lanePictures: Set<FfiPicture> {
        Set(snapshot.lanes.compactMap { pet(for: $0)?.picture } + (snapshot.presentation?.tests ?? []).map(\.pet.picture))
    }
}
