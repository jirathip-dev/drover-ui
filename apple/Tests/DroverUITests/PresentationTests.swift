import DroverFFI
@testable import DroverUI
import Foundation
import SwiftUI
import Testing

@Suite("Shared presentation")
struct PresentationTests {
    @Test func railsConnectVisibleRowsAcrossSectionsAndRespectRepoScope() {
        let edge = FfiEdge(repo: "atlas", prerequisite: 1, dependent: 2)
        let rows = queueRails(
            keys: ["atlas#1", "", "ledger#2", "atlas#2"], edges: [edge], focus: "atlas#2", compact: true
        )
        #expect(rows.map(\.node) == [true, false, false, true])
        #expect(rows.allSatisfy { !$0.tracks.isEmpty && $0.width <= 50 })
        #expect(rows.last?.blocked == true)
        #expect(rows.last?.focused == true)
        let filtered = queueRails(keys: ["atlas#1", "ledger#2"], edges: [edge], focus: nil, compact: false)
        #expect(filtered.allSatisfy { $0.tracks.isEmpty && $0.width == 0 })
    }

    @Test func nestedMarkdownPreservesListAndTableStructure() {
        let source = "1. **Bold with _emphasis_**\n   - [x] Done\n\n|Name|State|\n|---|---|\n|Job|~~old~~|"
        let blocks = activityBlocks(raw: source, lane: false)
        #expect(blocks.contains { $0.marker == "1." })
        #expect(blocks.contains { $0.marker == "☑" && $0.indent > 0 })
        let spans = blocks.flatMap(\.lines).flatMap(\.spans)
        #expect(spans.contains { $0.text == "emphasis" && $0.strong && $0.emphasis })
        #expect(spans.contains { $0.text == "old" && $0.strike })
        #expect(blocks.contains { $0.kind == "table" && $0.columns.count == 2 })
        let link = activityBlocks(raw: "https://x.com/~user/page", lane: false)
        #expect(link.flatMap(\.lines).flatMap(\.spans).compactMap(\.link) == ["https://x.com/~user/page"])
        let item = activityBlocks(raw: "- foo\n  # bar", lane: false)
        #expect(item.map(\.kind) == ["bullet", "heading"])
    }

    @Test func connectionAttemptsCanAlwaysBeAbandoned() {
        let clean = SheetExit(dirty: false, pending: true, cancellable: true)
        #expect(!clean.locked && clean.showsButton && !clean.blocksSwipe)
        #expect(clean.step == .dismiss)
        let edited = SheetExit(dirty: true, pending: true, cancellable: true)
        #expect(!edited.locked && edited.showsButton && edited.blocksSwipe)
        #expect(edited.step == .confirm)
        let firstRun = SheetExit(dirty: true, pending: true, required: true, cancellable: true)
        #expect(!firstRun.locked && firstRun.showsButton && firstRun.blocksSwipe)
        #expect(firstRun.step == .stay)
    }

    @Test func submissionsStayProtectedWhilePending() {
        for dirty in [false, true] {
            let exit = SheetExit(dirty: dirty, pending: true)
            #expect(exit.locked && exit.showsButton && exit.blocksSwipe)
            #expect(exit.step == .stay)
        }
        let idle = SheetExit(dirty: false, pending: false, required: true, cancellable: true)
        #expect(!idle.showsButton && idle.blocksSwipe)
    }

    @Test func eventColorsMatchAcrossTheListAndDetail() {
        #expect(eventTone(kind: "checks-fail") == .bad)
        #expect(eventTone(kind: "merged") == .ok)
        #expect(eventTone(kind: "ask-answered") == .ok)
        #expect(eventTone(kind: "rate-limited") == .muted)
        #expect(eventTone(kind: "review-start") == .purple)
        #expect(eventTone(kind: "other") == .muted)
    }

    @Test func preserveNativeToolStatesAndTokens() throws {
        let root = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent()
            .deletingLastPathComponent().deletingLastPathComponent()
        let raw = try String(contentsOf: root.appendingPathComponent("design/output.txt"), encoding: .utf8)
        let blocks = activityBlocks(raw: raw, lane: true)
        #expect(blocks.first?.kind == "prompt")
        #expect(blocks.filter { $0.kind == "tool" }.map(\.status) == ["completed", "failed"])
        #expect(blocks.contains { $0.kind == "error" && $0.lines.first?.text == "error: assertion failed" })
        let source = try #require(blocks.first { $0.kind == "code" })
        let tokens = source.lines.flatMap(\.spans)
        #expect(tokens.contains { $0.ink == "keyword" && $0.text == "fn" })
        #expect(tokens.contains { $0.ink == "string" && $0.text.contains("ไทย") })
        #expect(blocks.first { $0.kind == "diff" }?.lines.map(\.kind) == ["meta", "del", "add"])
    }

    @Test func aLargeDiffKeepsFullTotalsAndSaysWhatIsMissing() async throws {
        let small = await LoadedDiff.parse(FixtureData.samplePrDiff)
        #expect(small.patch.notice == nil)
        #expect(small.patch.files == 1 && small.patch.additions > 0 && small.patch.deletions == 0)
        let file = "diff --git a/x.sql b/x.sql\n--- a/x.sql\n+++ b/x.sql\n@@ -1 +1,95 @@\n--- old\n"
            + String(repeating: "+++ new\n", count: 95)
        let raw = String(repeating: file, count: 100)
        let large = await LoadedDiff.parse(raw)
        #expect(large.raw == raw)
        #expect(large.patch.totals == "100 files · +9500 −100")
        #expect(large.patch.filesShown == 8 && large.patch.linesShown == 800 && large.patch.lines == 10_000)
        #expect(large.patch.notice == "Showing 8 of 100 files, 800 of 10000 lines")
        #expect(large.patch.block.lines.count == 800)
        let link = forgeUrl(kind: .diff, repo: "atlas", number: 7, url: "", provider: "anvil",
                            slug: "", base: "", pageHost: "mini.example.com")
        #expect(link == "https://mini.example.com:3443/atlas/pulls/7/files")
    }

    #if os(macOS)
        @Test @MainActor func longDiffLinesScrollInsideAnIPhoneWideCard() async {
            let long = "+let value = \"" + String(repeating: "x", count: 400) + "\""
            let diff = await LoadedDiff.parse("diff --git a/x.swift b/x.swift\n@@ -0,0 +1 @@\n" + long)
            let host = NSHostingView(rootView: DiffViewer(diff: diff, link: nil).frame(width: 358))
            let window = NSWindow(
                contentRect: CGRect(x: 0, y: 0, width: 358, height: 400), styleMask: .borderless,
                backing: .buffered, defer: false
            )
            window.isReleasedWhenClosed = false
            window.contentView = host
            defer { window.close() }
            func scrolls(_ view: NSView) -> [NSScrollView] {
                (view as? NSScrollView).map { [$0] } ?? view.subviews.flatMap(scrolls)
            }
            host.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
            let widest = scrolls(host).compactMap(\.documentView?.frame.width).max() ?? 0
            #expect(scrolls(host).allSatisfy { $0.frame.width <= 358 })
            #expect(widest > 400 * 6)
        }
    #endif

    @Test(arguments: [
        (.Http(status: 502, message: "bad gateway"), "bad gateway"),
        (.Http(status: 502, message: ""), "HTTP 502"),
        (.Network(message: "refused", offline: true), "Offline — unable to reach server"),
        (.Network(message: "error decoding response body", offline: false), "error decoding response body"),
        (.Decode(message: "expected value"), "expected value"),
        (.BadUrl(url: "x:"), "bad URL: x:"),
        (.Local(message: "not connected"), "not connected"),
        (.Cache(message: "disk full"), "disk full"),
    ] as [(FfiError, String)])
    func errorsReadAsPlainTextInsteadOfTheSwiftEnum(error: FfiError, expected: String) {
        let shown = (error as any Error).localizedDescription
        #expect(shown == expected)
        #expect(!shown.contains("FfiError."))
        #expect(!shown.contains("DroverFFI."))
    }

    @Test func approvalAnswersUseTheSharedContract() throws {
        let approval = FfiAskRecord(
            id: "a1", repo: "atlas", issue: 7, kind: "design-approval", question: "Ship it?",
            options: ["Approve design", "Request revisions", "Park", "Split it"], status: "open",
            answer: nil, answeredBy: nil, createdAt: 1, answeredAt: nil, images: []
        )
        #expect(askIsApproval(ask: approval))
        #expect(askButtons(ask: approval).map(\.answer) == ["1", "3", "4"])
        #expect(askButtons(ask: approval).map(\.label) == ["Approve design", "Park", "Split it"])
        #expect(try askTextAnswer(ask: approval, draft: " tighten scope ") == "Request revisions: tighten scope")
        #expect(throws: FfiError.self) { try askTextAnswer(ask: approval, draft: " ") }
        let plain = FfiAskRecord(
            id: "a2", repo: "atlas", issue: nil, kind: "question", question: "Pick one",
            options: ["Yes", "No"], status: "open",
            answer: nil, answeredBy: nil, createdAt: 1, answeredAt: nil, images: []
        )
        #expect(askButtons(ask: plain).map(\.answer) == ["1", "2"])
        #expect(try askTextAnswer(ask: plain, draft: " free ") == "free")
    }

    @Test func laneRunsSurviveCompletionButNotReplacement() {
        func lane(_ state: String, _ since: Int64, exit: Int32? = nil) -> FfiLaneInfo {
            FfiLaneInfo(
                name: "drv-1", repo: "atlas", issue: 7, role: "impl", state: state, cwd: "/w", exit: exit,
                acp: nil, account: nil, model: nil, effort: nil, since: since, tokS: nil, rssBytes: nil,
                cpuPct: nil, branch: nil, prNumber: nil, isLive: state == "running"
            )
        }
        let done = [lane("done", 160, exit: 0)]
        let run = runObserve(run: runBindLane(lane: lane("running", 100)), lanes: done)
        #expect(runCurrent(run: run, lanes: done) == done.first)
        #expect(!runReplaced(run: run, lanes: done))
        let next = [lane("running", 200)]
        #expect(runCurrent(run: run, lanes: next) == nil)
        #expect(runObserve(run: run, lanes: next).phase == .replaced)
    }

    @Test func anvilLinksResolveForRemoteDevices() {
        let url = forgeUrl(
            kind: .pull, repo: "atlas", number: 14, url: "http://127.0.0.1:7781/api/v1/repos/atlas/pulls/14",
            provider: "anvil", slug: "", base: "", pageHost: "mini.tail.ts.net"
        )
        #expect(url == "https://mini.tail.ts.net:3443/atlas/pulls/14")
    }
}
