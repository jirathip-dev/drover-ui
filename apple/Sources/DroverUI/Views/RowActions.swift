import DroverFFI
import SwiftUI

/// What a row offers besides opening it: the question that waits on it, and its pull request.
enum RowAction: Hashable, Identifiable {
    case answer(ask: String)
    case pull(URL)

    var id: Self { self }

    var title: String {
        switch self {
        case .answer: "Answer"
        case .pull: "PR"
        }
    }

    var icon: FfiIcon {
        switch self {
        case .answer: .alert
        case .pull: .pull
        }
    }

    /// Amber only says that something needs the owner.
    func tint(_ palette: Palette) -> Color {
        switch self {
        case .answer: palette.need
        case .pull: palette.link
        }
    }
}

extension BoardModel {
    func actions(for entry: FfiQueueEntry) -> [RowAction] {
        actions(ask: openAsk(entry.repo, entry.issue), repo: entry.repo, pr: entry.prNumber, url: entry.prUrl)
    }

    func actions(for done: FfiRecentDone) -> [RowAction] {
        actions(repo: done.repo, pr: done.prNumber)
    }

    /// A finished lane keeps its pull request but no longer needs the owner.
    func actions(for lane: FfiLaneInfo) -> [RowAction] {
        guard let repo = lane.repo else { return [] }
        let row = presentation(for: lane)
        let needs = row.map { $0.signal.tone == .need } ?? lane.isLive
        return actions(ask: needs ? openAsk(repo, lane.issue) : nil, repo: repo, pr: row?.pr ?? lane.prNumber, url: row?.prUrl)
    }

    /// An event needs the owner only while the question it reports is still open.
    func actions(for event: FfiEventRecord, prUrl: String? = nil) -> [RowAction] {
        let row = eventRow(event: event, issueTitle: "")
        let asked = row.signal.tone == .need ? ParsedEventData.parse(event.dataJson).askID : nil
        return actions(ask: openAsks.first { $0.id == asked }, repo: event.repo, pr: row.pr, url: prUrl)
    }

    func actions(for pull: FfiPullRow) -> [RowAction] {
        actions(repo: pull.repo, pr: pull.number, url: pull.url)
    }

    /// A Fleet row answers only its own question. Its pull request is in the repo of what the row opens.
    func actions(for need: FfiNeedRow) -> [RowAction] {
        let ask = openAsks.first { need.id == "ask:\($0.id)" }
        let repo: String? = switch need.opens {
        case .requests: ask?.repo
        case .lane(let name): snapshot.lanes.first { $0.name == name }?.repo
        case .issue(let repo, _): repo
        case .nothing: nil
        }
        return repo.map { actions(ask: ask, repo: $0, pr: need.pr) } ?? []
    }

    private func openAsk(_ repo: String, _ issue: UInt64?) -> FfiAskRecord? {
        guard let issue else { return nil }
        return openAsks.first { $0.repo == repo && $0.issue == issue }
    }

    private func actions(ask: FfiAskRecord? = nil, repo: String, pr: UInt64?, url: String? = nil) -> [RowAction] {
        let link = pr.flatMap { forgeLink(.pull, repo: repo, number: $0, url: url) }
        return [ask.map { .answer(ask: $0.id) }, link.map(RowAction.pull)].compactMap(\.self)
    }
}

/// One button for each action. Answer only opens the question; nothing is sent from here.
struct RowActionButtons: View {
    @Environment(\.openURL) private var openURL
    @Environment(\.look) private var look
    let actions: [RowAction]
    let model: BoardModel
    /// Buttons behind a swiped row are filled, so both appearances use the colours dark enough for a white label.
    var filled = false

    var body: some View {
        ForEach(actions) { action in
            Button(action.title, systemImage: action.icon.symbol) {
                switch action {
                case .answer(let ask): model.open(.ask(id: ask))
                case .pull(let url): openURL(url)
                }
            }
            .tint(action.tint(filled ? SchemeID.cleanLight.palette : look.palette))
        }
    }
}

extension EnvironmentValues {
    /// Whether rows swipe. Only iPhone and iPad do.
    @Entry var rowsSwipe = RowSwipe.supported
}

/// Lets a row swipe to its actions. VoiceOver lists the same actions, and a full swipe runs none of them.
struct RowSwipe: ViewModifier {
    #if os(iOS)
        nonisolated static let supported = true
    #else
        nonisolated static let supported = false
    #endif

    @Environment(\.rowsSwipe) private var enabled
    let actions: [RowAction]
    let model: BoardModel

    func body(content: Content) -> some View {
        if !enabled || actions.isEmpty {
            content
        } else if #available(iOS 27.0, macOS 27.0, *) {
            content.swipeActions(edge: .trailing, allowsFullSwipe: false) {
                RowActionButtons(actions: actions.reversed(), model: model, filled: true)
            }
        } else {
            SnapRow(actions: actions, model: model) { content }
        }
    }
}

/// The page around rows that swipe. The system closes an open row when the page scrolls.
struct RowSwipePage: ViewModifier {
    @Environment(\.rowsSwipe) private var enabled

    func body(content: Content) -> some View {
        if enabled, #available(iOS 27.0, macOS 27.0, *) {
            content.swipeActionsContainer()
        } else {
            content
        }
    }
}

/// Swiping for iOS 26, where the system only offers it in a `List`: the row scrolls sideways and stops at its buttons.
struct SnapRow<Row: View>: View {
    let actions: [RowAction]
    let model: BoardModel
    @ViewBuilder let row: Row
    @State private var position = ScrollPosition(edge: .leading)

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 0) {
                row.containerRelativeFrame(.horizontal)
                HStack(spacing: 6) {
                    RowActionButtons(actions: actions, model: model, filled: true)
                }
                .buttonStyle(SnapButton { position.scrollTo(edge: .leading) })
                .padding(.leading, 10)
                .accessibilityHidden(true)
            }
            .scrollTargetLayout()
        }
        .scrollIndicators(.hidden)
        .scrollTargetBehavior(.viewAligned)
        .scrollPosition($position)
        .accessibilityActions { RowActionButtons(actions: actions, model: model) }
    }
}

private struct SnapButton: PrimitiveButtonStyle {
    let close: () -> Void

    func makeBody(configuration: Configuration) -> some View {
        Button {
            configuration.trigger()
            withAnimation { close() }
        } label: {
            configuration.label.labelStyle(.titleOnly)
                .font(.footnote.weight(.semibold)).foregroundStyle(.white)
                .frame(minWidth: 68, minHeight: 44)
                .background(.tint, in: .rect(cornerRadius: 16))
        }
        .buttonStyle(.plain)
    }
}
