// User-facing text for Rust client errors, worded by `ClientError::Display`.
import DroverFFI
import Foundation

extension FfiError: @retroactive LocalizedError {
    public var errorDescription: String? { ffiErrorText(error: self) }
}
