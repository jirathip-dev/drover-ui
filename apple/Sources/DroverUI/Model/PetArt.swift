import CoreGraphics
import DroverFFI
import Foundation
import ImageIO

/// One pet picture, cut into the cells this app shows. The shared core picks the cell and the size.
public struct PetArt: @unchecked Sendable {
    let stance: FfiStance
    private let cells: [UInt32: [CGImage]]

    /// `nil` when the bytes are not a pet picture.
    init?(data: Data) {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let sheet = CGImageSourceCreateImageAtIndex(source, 0, nil),
              let rows = petSheetRows(width: UInt32(sheet.width), height: UInt32(sheet.height))
        else { return nil }
        let size = CGSize(width: 192, height: sheet.height / Int(rows))
        let columns = sheet.width / Int(size.width)
        var cells: [UInt32: [CGImage]] = [:]
        var stance: FfiStance?
        for act in [FfiAct.working, .reviewing, .waiting] {
            let row = petPose(act: act, moving: false, ms: 0).row
            for column in 0..<columns {
                let corner = CGPoint(x: CGFloat(column) * size.width, y: CGFloat(row) * size.height)
                guard let cut = sheet.cropping(to: CGRect(origin: corner, size: size)), let drawn = Self.draw(cut) else { return nil }
                if act == .working, column == 0 { stance = petStance(cell: drawn.pixels) }
                cells[row, default: []].append(drawn.image)
            }
        }
        guard let stance else { return nil }
        self.stance = stance
        self.cells = cells
    }

    private static func draw(_ cell: CGImage) -> (image: CGImage, pixels: Data)? {
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: cell.width, height: cell.height, bitsPerComponent: 8,
                                      bytesPerRow: cell.width * 4, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        context.draw(cell, in: CGRect(x: 0, y: 0, width: cell.width, height: cell.height))
        guard let bytes = context.data, let image = context.makeImage() else { return nil }
        return (image, Data(bytes: bytes, count: cell.width * cell.height * 4))
    }

    func cell(_ pose: FfiPose) -> CGImage? {
        let row = cells[pose.row] ?? []
        return row.indices.contains(Int(pose.column)) ? row[Int(pose.column)] : nil
    }
}

extension FfiPicture {
    var key: String { sheet ?? id }
    /// The picture this app ships, for a server picture that cannot be read.
    var own: FfiPicture { FfiPicture(id: id, sheet: nil) }
}

extension BoardModel {
    var overview: FfiOverview {
        snapshot.presentation?.overview ?? overviewSample(lanes: snapshot.lanes, asks: snapshot.asks, now: referenceNow)
    }

    func art(for picture: FfiPicture) -> PetArt? {
        switch petArt[picture.key] {
        case .some(.some(let art)): art
        case .some(.none): petArt[picture.own.key] ?? nil
        case .none: nil
        }
    }

    func open(_ target: FfiOpens) -> URL? {
        switch target {
        case .requests: showRequests = true
        case .lane(let name): selectedLane = snapshot.lanes.first { $0.name == name }
        case .issue(let repo, let issue):
            guard let entry = snapshot.queue.first(where: { $0.repo == repo && $0.issue == issue }) else {
                return forgeLink(.issue, repo: repo, number: issue, url: nil)
            }
            selectedQueueItem = entry
        case .nothing: break
        }
        return nil
    }
}
