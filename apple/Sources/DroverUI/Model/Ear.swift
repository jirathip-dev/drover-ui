// UniFFI `BoardListener` bridge turning Rust SSE callbacks into an ordered `AsyncStream` for `@MainActor`.
import DroverFFI
import Foundation

/// One update emitted by `DroverFfiClient.subscribe`.
public enum BoardUpdate: Sendable {
    case state(FfiBoardState)
    case connection(FfiConnectionState)
    case event(FfiStreamEvent)
    case end(FfiError?)
}

/// Thread-safe callback sink owned by an active `Subscription`.
internal final class Ear: BoardListener, @unchecked Sendable {
    internal let stream: AsyncStream<BoardUpdate>
    private let continuation: AsyncStream<BoardUpdate>.Continuation

    internal init() {
        (stream, continuation) = AsyncStream.makeStream(of: BoardUpdate.self)
    }

    internal func onState(state: FfiBoardState) {
        continuation.yield(.state(state))
    }

    internal func onConnection(state: FfiConnectionState) {
        continuation.yield(.connection(state))
    }

    internal func onEvent(event: FfiStreamEvent) {
        continuation.yield(.event(event))
    }

    internal func onEnd(error: FfiError?) {
        continuation.yield(.end(error))
        continuation.finish()
    }
}
