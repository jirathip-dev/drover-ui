// Swift <-> Rust round-trips through the UniFFI 0.33 generated bindings for drover-ffi.
import Darwin
import DroverFFI
import Foundation
import Testing

@Test func bindingsMatchRustCrateVersion() {
    #expect(!ffiVersion().isEmpty)
}

@Test func sseDecoderTracksEventCursorAcrossChunks() {
    let decoder = SseDecoder(lastId: "")
    #expect(decoder.feed(chunk: Data("id: 7\nevent: upd".utf8)).isEmpty)
    #expect(decoder.feed(chunk: Data("ate\ndata: tick\n\n".utf8)) == [.update(reason: "tick", id: "7")])
    #expect(decoder.lastId() == "7")
}

@Test func clientValidatesUrlNormalizesAndUpdatesToken() throws {
    #expect(throws: FfiError.self) {
        try DroverFfiClient(
            config: FfiServerConfig(
                baseUrl: "ftp://invalid.example",
                bearerToken: nil,
                retryMs: 100,
                timeoutSecs: 5,
                cachePath: nil
            )
        )
    }
    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:1/",
            bearerToken: "secret",
            retryMs: 100,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    #expect(client.baseUrl() == "http://127.0.0.1:1")
    client.setBearerToken(token: nil)
    #expect(client.state().connection == .disconnected)
    #expect(client.moveToTopOrder(repo: "drover-ui", issue: 51) == [51])
}

@Test func unreachableServerSurfacesTypedFfiError() async throws {
    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:1",
            bearerToken: nil,
            retryMs: 100,
            timeoutSecs: 2,
            cachePath: nil
        )
    )
    await #expect(throws: FfiError.self) {
        _ = try await client.health()
    }
}

final class ProbeListener: BoardListener, @unchecked Sendable {
    private let lock = NSLock()
    private var states: [FfiConnectionState] = []
    private var waiter: CheckedContinuation<FfiConnectionState, Never>?
    private var ended = false
    private var endError: FfiError?
    private var endWaiter: CheckedContinuation<FfiError?, Never>?

    func onState(state: FfiBoardState) {}
    func onEvent(event: FfiStreamEvent) {}

    func onEnd(error: FfiError?) {
        let next: CheckedContinuation<FfiError?, Never>? = lock.withLock {
            ended = true
            endError = error
            let pending = endWaiter
            endWaiter = nil
            return pending
        }
        next?.resume(returning: error)
    }

    func onConnection(state: FfiConnectionState) {
        let next: CheckedContinuation<FfiConnectionState, Never>? = lock.withLock {
            states.append(state)
            let pending = waiter
            waiter = nil
            return pending
        }
        next?.resume(returning: state)
    }

    func firstConnection() async -> FfiConnectionState {
        await withCheckedContinuation { continuation in
            let existing: FfiConnectionState? = lock.withLock {
                if let first = states.first { return first }
                waiter = continuation
                return nil
            }
            if let existing { continuation.resume(returning: existing) }
        }
    }

    func waitForEnd() async -> FfiError? {
        await withCheckedContinuation { continuation in
            let existing: (Bool, FfiError?) = lock.withLock {
                if ended { return (true, endError) }
                endWaiter = continuation
                return (false, nil)
            }
            if existing.0 { continuation.resume(returning: existing.1) }
        }
    }
}

/// Minimal loopback HTTP server returning a fixed status code and counting incoming requests.
private final class FixedStatusLoopbackServer: @unchecked Sendable {
    private let serverFd: Int32
    let port: UInt16
    private let lock = NSLock()
    private var hits = 0
    private var stopped = false

    var requestCount: Int { lock.withLock { hits } }

    init(statusLine: String, body: String) throws {
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw POSIXError(.EIO) }
        var yes: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0, Darwin.listen(fd, 8) == 0 else {
            Darwin.close(fd)
            throw POSIXError(.EADDRINUSE)
        }

        var boundAddr = sockaddr_in()
        var addrLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &boundAddr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.getsockname(fd, sockPtr, &addrLen)
            }
        }
        self.serverFd = fd
        self.port = UInt16(bigEndian: boundAddr.sin_port)

        let payload = Data(
            "HTTP/1.1 \(statusLine)\r\nContent-Type: text/plain\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
                .utf8
        )
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            var buf = [UInt8](repeating: 0, count: 2048)
            while let self, !self.isStopped {
                let clientFd = Darwin.accept(fd, nil, nil)
                if clientFd < 0 { break }
                _ = Darwin.recv(clientFd, &buf, buf.count, 0)
                self.lock.withLock { self.hits += 1 }
                payload.withUnsafeBytes { raw in
                    if let base = raw.baseAddress {
                        _ = Darwin.send(clientFd, base, raw.count, 0)
                    }
                }
                Darwin.close(clientFd)
            }
        }
    }

    private var isStopped: Bool { lock.withLock { stopped } }

    func stop() {
        let shouldClose: Bool = lock.withLock {
            if stopped { return false }
            stopped = true
            return true
        }
        if shouldClose {
            Darwin.shutdown(serverFd, SHUT_RDWR)
            Darwin.close(serverFd)
        }
    }

    deinit {
        stop()
    }
}

@Test func subscriptionNotifiesSwiftListenerAndCancelsCleanly() async throws {
    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:1",
            bearerToken: nil,
            retryMs: 100,
            timeoutSecs: 2,
            cachePath: nil
        )
    )
    let probe = ProbeListener()
    let sub = try client.subscribe(doneHours: 24, eventsLimit: 25, listener: probe)
    let first = await probe.firstConnection()
    sub.cancel()
    #expect(first == .connecting || first == .reconnecting || first == .offline)
}

@Test func subscriptionStopsPermanentlyOnHttp403FromLocalhostServer() async throws {
    let server = try FixedStatusLoopbackServer(statusLine: "403 Forbidden", body: "forbidden")
    defer { server.stop() }

    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: "wrong-token",
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    let probe = ProbeListener()
    let sub = try client.subscribe(doneHours: 24, eventsLimit: 25, listener: probe)

    let endError = await probe.waitForEnd()
    guard case .Http(let status, _) = endError else {
        Issue.record("Expected FfiError.Http(403), got \(String(describing: endError))")
        return
    }
    #expect(status == 403)

    // Wait for the background Rust stream task to exit after delivering onEnd.
    let deadline = ContinuousClock.now + .seconds(3)
    while !sub.isFinished(), ContinuousClock.now < deadline {
        await Task.yield()
    }
    #expect(sub.isFinished())
    #expect(server.requestCount == 1)
    #expect(client.state().connection == .disconnected)
}

/// Loopback HTTP + SSE test server for exercising real `DroverFfiClient` flows from Swift.
private final class MockDroverLoopbackServer: @unchecked Sendable {
    private let serverFd: Int32
    let port: UInt16
    private let lock = NSLock()
    private var stopped = false
    private var sseFds: [Int32] = []
    private var sseDisconnects = 0
    private var sseDisconnectTarget = 0
    private var sseDisconnectWaiter: CheckedContinuation<Void, Never>?
    private var windows: [ClosedRange<Int64>]
    private var windowIndex = 0

    init(eventWindows: [ClosedRange<Int64>] = [1...20]) throws {
        self.windows = eventWindows
        let fd = Darwin.socket(AF_INET, SOCK_STREAM, 0)
        guard fd >= 0 else { throw POSIXError(.EIO) }
        var yes: Int32 = 1
        _ = setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &yes, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = 0
        addr.sin_addr = in_addr(s_addr: inet_addr("127.0.0.1"))

        let bound = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.bind(fd, sockPtr, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bound == 0, Darwin.listen(fd, 32) == 0 else {
            Darwin.close(fd)
            throw POSIXError(.EADDRINUSE)
        }

        var boundAddr = sockaddr_in()
        var addrLen = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &boundAddr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sockPtr in
                Darwin.getsockname(fd, sockPtr, &addrLen)
            }
        }
        self.serverFd = fd
        self.port = UInt16(bigEndian: boundAddr.sin_port)

        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            while let self, !self.isStopped {
                let clientFd = Darwin.accept(fd, nil, nil)
                if clientFd < 0 { break }
                var noSigPipe: Int32 = 1
                _ = setsockopt(clientFd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))
                DispatchQueue.global(qos: .userInitiated).async { [weak self] in
                    self?.handleConnection(clientFd)
                }
            }
        }
    }

    private var isStopped: Bool { lock.withLock { stopped } }

    private func handleConnection(_ clientFd: Int32) {
        var buf = [UInt8](repeating: 0, count: 4096)
        let n = Darwin.recv(clientFd, &buf, buf.count, 0)
        guard n > 0, let request = String(bytes: buf[0..<n], encoding: .utf8) else {
            Darwin.close(clientFd)
            return
        }
        let firstLine = request.split(separator: "\r\n", maxSplits: 1).first ?? ""
        let parts = firstLine.split(separator: " ")
        let target = parts.count >= 2 ? String(parts[1]) : "/"
        let path = target.split(separator: "?", maxSplits: 1).first.map(String.init) ?? target

        if path == "/api/v1/stream" {
            let head =
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\n\r\nid: 1\nevent: update\ndata: initial\n\n"
            sendAll(clientFd, Data(head.utf8))
            let keepOpen: Bool = lock.withLock {
                if stopped { return false }
                sseFds.append(clientFd)
                return true
            }
            if !keepOpen {
                Darwin.close(clientFd)
                return
            }
            var eofBuf = [UInt8](repeating: 0, count: 1)
            while Darwin.recv(clientFd, &eofBuf, eofBuf.count, 0) > 0 {}
            let waiter: CheckedContinuation<Void, Never>? = lock.withLock {
                sseFds.removeAll { $0 == clientFd }
                sseDisconnects += 1
                guard sseDisconnects >= sseDisconnectTarget, let w = sseDisconnectWaiter else {
                    return nil
                }
                sseDisconnectWaiter = nil
                return w
            }
            Darwin.close(clientFd)
            waiter?.resume()
            return
        }

        let jsonBody: String
        switch path {
        case "/api/v1/status":
            jsonBody = #"{"now":1000,"repos":[{"name":"demo","paused":false}]}"#
        case "/api/v1/stats":
            jsonBody = #"{"merged_7d":1,"queued":0}"#
        case "/api/v1/queue":
            jsonBody = #"{"items":[],"recent_done":[],"done_hours":24}"#
        case "/api/v1/lanes", "/api/v1/asks", "/api/v1/issues":
            jsonBody = "[]"
        case "/api/v1/jobs":
            jsonBody = #"{"jobs":[]}"#
        case "/api/v1/setup":
            jsonBody = #"{"repos":[]}"#
        case "/api/v1/events":
            let range: ClosedRange<Int64> = lock.withLock {
                let idx = min(windowIndex, max(0, windows.count - 1))
                windowIndex += 1
                return windows[idx]
            }
            let items = range.reversed().map { seq in
                #"{"seq":\#(seq),"ts":\#(1000 + seq),"repo":"demo","issue":51,"kind":"checks","actor":"drover","data":{}}"#
            }
            jsonBody = "[" + items.joined(separator: ",") + "]"
        default:
            let body = #"{"error":"not found"}"#
            let resp =
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: \(body.utf8.count)\r\nConnection: close\r\n\r\n\(body)"
            sendAll(clientFd, Data(resp.utf8))
            Darwin.close(clientFd)
            return
        }

        let resp =
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: \(jsonBody.utf8.count)\r\nConnection: close\r\n\r\n\(jsonBody)"
        sendAll(clientFd, Data(resp.utf8))
        Darwin.close(clientFd)
    }

    func pushSseUpdate(id: String, data: String) {
        let frame = Data("id: \(id)\nevent: update\ndata: \(data)\n\n".utf8)
        lock.withLock {
            for fd in sseFds {
                sendAll(fd, frame, flags: MSG_DONTWAIT)
            }
        }
    }

    func waitForSseDisconnect(count: Int = 1) async {
        await withCheckedContinuation { cont in
            let alreadyDisconnected: Bool = lock.withLock {
                if sseDisconnects >= count { return true }
                sseDisconnectTarget = count
                sseDisconnectWaiter = cont
                return false
            }
            if alreadyDisconnected { cont.resume() }
        }
    }

    private func sendAll(_ fd: Int32, _ data: Data, flags: Int32 = 0) {
        data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var sent = 0
            while sent < raw.count {
                let n = Darwin.send(fd, base.advanced(by: sent), raw.count - sent, flags)
                if n <= 0 { break }
                sent += n
            }
        }
    }

    func stop() {
        let (shouldClose, waiter): (Bool, CheckedContinuation<Void, Never>?) = lock.withLock {
            if stopped { return (false, nil) }
            stopped = true
            for fd in sseFds {
                Darwin.shutdown(fd, SHUT_RDWR)
            }
            sseFds = []
            let pending = sseDisconnectWaiter
            sseDisconnectWaiter = nil
            return (true, pending)
        }
        waiter?.resume()
        if shouldClose {
            Darwin.shutdown(serverFd, SHUT_RDWR)
            Darwin.close(serverFd)
        }
    }

    deinit {
        stop()
    }
}

final class EventCaptureListener: BoardListener, @unchecked Sendable {
    private let lock = NSLock()
    private var eventIds: [String] = []
    private var live = false
    private var liveWaiter: CheckedContinuation<Void, Never>?
    private var eventWaiter: CheckedContinuation<String, Never>?

    var recordedEventIds: [String] { lock.withLock { eventIds } }

    func onState(state: FfiBoardState) {}
    func onEnd(error: FfiError?) {}

    func onConnection(state: FfiConnectionState) {
        guard state == .live else { return }
        let waiter: CheckedContinuation<Void, Never>? = lock.withLock {
            live = true
            let w = liveWaiter
            liveWaiter = nil
            return w
        }
        waiter?.resume()
    }

    func onEvent(event: FfiStreamEvent) {
        guard case .update(_, let id) = event else { return }
        let waiter: CheckedContinuation<String, Never>? = lock.withLock {
            eventIds.append(id)
            let w = eventWaiter
            eventWaiter = nil
            return w
        }
        waiter?.resume(returning: id)
    }

    func waitForLive() async {
        await withCheckedContinuation { cont in
            let alreadyLive: Bool = lock.withLock {
                if live { return true }
                liveWaiter = cont
                return false
            }
            if alreadyLive { cont.resume() }
        }
    }

    func waitForFirstEventId() async -> String {
        await withCheckedContinuation { cont in
            let existing: String? = lock.withLock {
                if let first = eventIds.first { return first }
                eventWaiter = cont
                return nil
            }
            if let existing { cont.resume(returning: existing) }
        }
    }
}

@Test func tokenRotationCancelsActiveSubscriptionAndDropsSubsequentSseEvents() async throws {
    let server = try MockDroverLoopbackServer()
    defer { server.stop() }

    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: "token-a",
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    let listener = EventCaptureListener()
    let sub = try client.subscribe(doneHours: 24, eventsLimit: 20, listener: listener)

    await listener.waitForLive()
    #expect(await listener.waitForFirstEventId() == "1")

    client.setBearerToken(token: "token-b")

    let deadline = ContinuousClock.now + .seconds(3)
    while !sub.isFinished(), ContinuousClock.now < deadline {
        await Task.yield()
    }
    #expect(sub.isFinished())
    #expect(client.state().connection == .disconnected)

    server.pushSseUpdate(id: "2", data: "stale-after-rotation")
    await server.waitForSseDisconnect()

    let nextListener = EventCaptureListener()
    let nextSub = try client.subscribe(doneHours: 24, eventsLimit: 20, listener: nextListener)
    await nextListener.waitForLive()
    #expect(await nextListener.waitForFirstEventId() == "1")
    nextSub.cancel()
    await server.waitForSseDisconnect(count: 2)

    #expect(listener.recordedEventIds == ["1"])
}

@Test func setMaxRetainedEventsCapsSnapshotAcrossSlidingWindows() async throws {
    let server = try MockDroverLoopbackServer(eventWindows: [1...80, 41...120, 81...160, 121...200])
    defer { server.stop() }

    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: nil,
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    client.setMaxRetainedEvents(maxEvents: 100)

    for _ in 0..<4 {
        _ = try await client.refresh(doneHours: 24, eventsLimit: 80)
    }

    let seqs = client.state().snapshot.events.map(\.seq)
    #expect(seqs == Array((101...200).reversed()))
}

@Test func boardStateRevisionIncreasesMonotonicallyAcrossRefreshesAndTokenRotation() async throws {
    let server = try MockDroverLoopbackServer(eventWindows: [1...5, 2...6])
    defer { server.stop() }

    let client = try DroverFfiClient(
        config: FfiServerConfig(
            baseUrl: "http://127.0.0.1:\(server.port)",
            bearerToken: "tok-a",
            retryMs: 50,
            timeoutSecs: 5,
            cachePath: nil
        )
    )
    let r0 = client.state().revision
    let r1 = try await client.refresh(doneHours: 24, eventsLimit: 20).revision
    let r2 = try await client.refresh(doneHours: 24, eventsLimit: 20).revision
    client.setBearerToken(token: "tok-b")
    let r3 = client.state().revision

    #expect(r0 < r1)
    #expect(r1 < r2)
    #expect(r2 < r3)
}
