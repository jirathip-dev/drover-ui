// Toast lifetime, recovery and dismissal on a controlled clock.
import AppKit
import DroverFFI
@testable import DroverUI
import Foundation
import SwiftUI
import Testing

/// Virtual time: a sleep returns only once `advance` passes its deadline.
final class ToastClock: @unchecked Sendable {
    private struct Sleeper {
        let due: Duration
        let resume: CheckedContinuation<Void, any Error>
    }

    private let lock = NSLock()
    private var now = Duration.zero
    private var lastID = 0
    private var sleepers: [Int: Sleeper] = [:]
    private var started = 0

    var time: Duration { lock.withLock { now } }

    /// Timers that have begun, including cancelled ones.
    var startedCount: Int { lock.withLock { started } }

    func sleep(_ duration: Duration) async throws {
        let id = lock.withLock { () -> Int in
            lastID += 1
            return lastID
        }
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, any Error>) in
                let cancelled = lock.withLock { () -> Bool in
                    started += 1
                    if Task.isCancelled { return true }
                    sleepers[id] = Sleeper(due: now + duration, resume: cont)
                    return false
                }
                if cancelled { cont.resume(throwing: CancellationError()) }
            }
        } onCancel: {
            lock.withLock { sleepers.removeValue(forKey: id) }?.resume.resume(throwing: CancellationError())
        }
    }

    func advance(_ duration: Duration) {
        let due = lock.withLock { () -> [Sleeper] in
            now += duration
            let ready = sleepers.filter { $0.value.due <= now }
            for id in ready.keys { sleepers.removeValue(forKey: id) }
            return Array(ready.values)
        }
        for sleeper in due { sleeper.resume.resume() }
    }
}

@MainActor
private struct ToastBench {
    let clock = ToastClock()
    let service = ControlledBoardService()
    let model: BoardModel

    init() {
        let clock = clock
        model = BoardModel(
            service: service,
            credentials: MemoryCredentials(),
            preferencesStore: MemoryPreferences(),
            toastSleep: { try await clock.sleep($0) }
        )
    }

    /// Shows a toast and waits until its timer is running.
    func show(_ text: String, _ tone: Tone) async {
        let before = clock.startedCount
        model.showToast(text, tone: tone)
        await timerStarted(after: before)
    }

    func timerStarted(after count: Int) async {
        for _ in 0..<200 where clock.startedCount <= count { await Task.yield() }
        #expect(clock.startedCount > count)
    }

    func advance(_ duration: Duration) async {
        clock.advance(duration)
        for _ in 0..<50 { await Task.yield() }
    }
}

@Test(arguments: [(Tone.neutral, 4_000), (.good, 4_000), (.accent, 4_000), (.need, 7_000), (.bad, 7_000)])
@MainActor func aToastDismissesItselfAfterTheTimeoutForItsTone(tone: Tone, millis: Int) async {
    let bench = ToastBench()
    await bench.show("Saved", tone)
    await bench.advance(.milliseconds(millis - 1))
    #expect(bench.model.toast?.text == "Saved")
    await bench.advance(.milliseconds(1))
    #expect(bench.model.toast == nil)
}

@Test(arguments: ["Copied", "Saved"])
@MainActor func aSecondToastStaysForItsFullTimeEvenWithTheSameText(second: String) async {
    let bench = ToastBench()
    await bench.show("Copied", .good)
    let first = bench.model.toast
    await bench.advance(.seconds(3))
    await bench.show(second, .good)
    #expect(bench.model.toast != first)
    await bench.advance(.milliseconds(3_999))
    #expect(bench.model.toast?.text == second)
    await bench.advance(.milliseconds(1))
    #expect(bench.model.toast == nil)
}

@Test @MainActor func aLiveRefreshClearsANetworkErrorToast() async {
    let bench = ToastBench()
    bench.service.failNextRefreshes([.Network(message: "connection refused", offline: false)])
    await bench.model.refresh()
    #expect(bench.model.toast?.text.contains("connection refused") == true)
    #expect(bench.model.toast?.tone == .bad)
    await bench.model.refresh()
    #expect(bench.model.boardState.connection == .live)
    #expect(bench.model.toast == nil)
}

@Test @MainActor func aReconnectClearsAStreamEndedToast() async throws {
    let bench = ToastBench()
    await bench.model.start()
    defer { bench.model.stop() }
    let listener = try #require(bench.service.latestListener)
    listener.onEnd(error: .Local(message: "connection reset"))
    for _ in 0..<200 where bench.model.toast == nil { await Task.yield() }
    #expect(bench.model.toast?.text.contains("Stream ended") == true)
    await bench.model.start()
    #expect(bench.model.toast == nil)
}

@Test @MainActor func aLiveRefreshKeepsUnrelatedToasts() async {
    let bench = ToastBench()
    for (text, tone) in [("Connected to https://example.com", Tone.good), ("Could not park atlas#7", .bad)] {
        bench.model.showToast(text, tone: tone)
        await bench.model.refresh()
        #expect(bench.model.toast?.text == text)
    }
}

@Test @MainActor func dismissingClearsAtOnceAndLeavesTheNextToastAlone() async {
    let bench = ToastBench()
    await bench.show("Copied", .good)
    await bench.advance(.seconds(3))
    bench.model.dismissToast()
    #expect(bench.model.toast == nil)
    await bench.show("Copied", .good)
    await bench.advance(.milliseconds(3_999))
    #expect(bench.model.toast?.text == "Copied")
}

@Test @MainActor func onlyADeliberateUpwardSwipeDismissesTheBanner() {
    #expect(ToastBanner.dismisses(CGSize(width: 5, height: -40)))
    #expect(!ToastBanner.dismisses(CGSize(width: 0, height: -10)))
    #expect(!ToastBanner.dismisses(CGSize(width: 0, height: 60)))
    #expect(!ToastBanner.dismisses(CGSize(width: 90, height: -40)))
}

@Test @MainActor func theDismissButtonIsTappableOutToTheCornersOfA44PointSquare() throws {
    let notice = ToastNotice(id: 1, text: "Copied", tone: .good, cause: .notice)
    var dismissed = 0
    let host = NSHostingView(rootView: ToastBanner(notice: notice) { dismissed += 1 }.frame(width: 320))
    host.frame = CGRect(origin: .zero, size: host.fittingSize)
    #expect(host.fittingSize.height >= 44)
    let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: false)
    window.contentView = host
    _ = NSApplication.shared
    window.orderFrontRegardless()
    defer { window.orderOut(nil) }
    host.layoutSubtreeIfNeeded()
    let edge = host.bounds.width
    let middle = host.bounds.midY
    for (x, y) in [(edge - 42, middle - 20), (edge - 2, middle + 20), (edge - 22, middle)] {
        let before = dismissed
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = try #require(NSEvent.mouseEvent(
                with: type, location: CGPoint(x: x, y: y), modifierFlags: [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1
            ))
            window.sendEvent(event)
        }
        #expect(dismissed == before + 1, "tap at \(x), \(y)")
    }
}
