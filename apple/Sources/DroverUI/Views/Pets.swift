// Pets as every screen draws them: standing on the lower edge of their place, moving only while the board is live.
import DroverFFI
import SwiftUI

/// The space for a pet at the left of a row, in points.
enum PetSlot {
    static let size = CGSize(width: 38, height: 36)
    static let pet: CGFloat = 30
    static let ground: CGFloat = 3
}

/// A pet as in its file, standing on the lower edge of a square of `size` points.
struct Portrait: View {
    @Environment(\.look) private var look
    let art: PetArt?
    let act: FfiAct
    let moving: Bool
    let offset: UInt64
    let size: CGFloat

    var body: some View {
        Color.clear.frame(width: size, height: size).overlay(alignment: .bottom) {
            if let art {
                let place = petPlace(stance: art.stance, size: Float(size))
                let edge = art.stance.dark && look.palette.dark ? Color.white.opacity(0.7) : .clear
                TimelineView(.animation(minimumInterval: 1 / 20, paused: !moving)) { clock in
                    let ms = moving ? UInt64(clock.date.timeIntervalSinceReferenceDate * 1000) + offset : 0
                    let pose = petPose(act: act, moving: moving, ms: ms)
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

/// The pet of the agent on a row. Its space stays when there is no agent yet, so titles line up.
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
        Portrait(art: model.art(for: pet.picture), act: pet.act, moving: moving, offset: 0, size: PetSlot.pet)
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
        return snapshot.lanes.first { $0.name == entry.lane }.flatMap(rowPetSample)
    }

    func pet(for lane: FfiLaneInfo) -> FfiRowPet? {
        if let row = presentation(for: lane) { return row.pet }
        return rowPetSample(lane: lane)
    }

    var queuePictures: Set<FfiPicture> { Set(snapshot.queue.compactMap { pet(for: $0)?.picture }) }
    var lanePictures: Set<FfiPicture> { Set(snapshot.lanes.compactMap { pet(for: $0)?.picture }) }
}
