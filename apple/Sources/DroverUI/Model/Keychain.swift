// Server URL and optional Bearer token persisted in Apple Keychain (`kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`).
import Foundation
import Security

/// Saved Drover server connection credentials.
public struct StoredServer: Codable, Equatable, Sendable {
    public let url: String
    public let token: String?

    public init(url: String, token: String? = nil) {
        self.url = url
        self.token = token
    }
}

/// Errors surfaced when persisting or removing server credentials.
public enum CredentialStoreError: LocalizedError, Equatable, Sendable {
    case encodingFailed(String)
    case keychainFailure(operation: String, status: OSStatus)

    public var errorDescription: String? {
        switch self {
        case .encodingFailed(let reason):
            return "Failed to encode credentials: \(reason)"
        case .keychainFailure(let operation, let status):
            if let message = SecCopyErrorMessageString(status, nil) as String? {
                return "Keychain \(operation) failed (\(status)): \(message)"
            }
            return "Keychain \(operation) failed (OSStatus \(status))"
        }
    }
}

/// Persistent credential storage (Keychain in production, in-memory double in tests).
public protocol CredentialStore: Sendable {
    func load() -> StoredServer?
    func save(_ server: StoredServer) throws
    func clear() throws
}

internal struct KeychainOperations: Sendable {
    let copyMatching: @Sendable (CFDictionary, UnsafeMutablePointer<CFTypeRef?>?) -> OSStatus
    let add: @Sendable (CFDictionary) -> OSStatus
    let update: @Sendable (CFDictionary, CFDictionary) -> OSStatus
    let delete: @Sendable (CFDictionary) -> OSStatus

    static let live = KeychainOperations(
        copyMatching: { query, result in SecItemCopyMatching(query, result) },
        add: { item in SecItemAdd(item, nil) },
        update: { query, attributes in SecItemUpdate(query, attributes) },
        delete: { query in SecItemDelete(query) }
    )
}

/// Keychain-backed store keeping bearer tokens out of plaintext `UserDefaults`.
public struct ServerKeychain: CredentialStore, Sendable {
    private let service: String
    private let account: String
    private let group: String?
    private let operations: KeychainOperations

    private var baseQuery: [CFString: CFTypeRef] {
        var query: [CFString: CFTypeRef] = [
            kSecClass: kSecClassGenericPassword,
            kSecAttrService: service as CFString,
            kSecAttrAccount: account as CFString,
        ]
        if let group { query[kSecAttrAccessGroup] = group as CFString }
        return query
    }

    public init(service: String = "dev.drover.app", account: String = "server", group: String? = nil) {
        self.init(service: service, account: account, group: group, operations: .live)
    }

    internal init(
        service: String = "dev.drover.app",
        account: String = "server",
        group: String? = nil,
        operations: KeychainOperations
    ) {
        self.service = service
        self.account = account
        self.group = group
        self.operations = operations
    }

    public func load() -> StoredServer? {
        var query = baseQuery
        query[kSecReturnData] = kCFBooleanTrue
        query[kSecMatchLimit] = kSecMatchLimitOne
        var found: CFTypeRef?
        guard operations.copyMatching(query as CFDictionary, &found) == errSecSuccess,
            let data = found as? Data
        else {
            return nil
        }
        return try? JSONDecoder().decode(StoredServer.self, from: data)
    }

    public func save(_ server: StoredServer) throws {
        let data: Data
        do {
            data = try JSONEncoder().encode(server)
        } catch {
            throw CredentialStoreError.encodingFailed(error.localizedDescription)
        }

        let updateAttributes: [CFString: CFTypeRef] = [
            kSecValueData: data as CFData,
            kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        let updateStatus = operations.update(baseQuery as CFDictionary, updateAttributes as CFDictionary)
        if updateStatus == errSecSuccess {
            return
        }
        guard updateStatus == errSecItemNotFound else {
            throw CredentialStoreError.keychainFailure(operation: "update", status: updateStatus)
        }

        var item = baseQuery
        item[kSecValueData] = data as CFData
        item[kSecAttrAccessible] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let addStatus = operations.add(item as CFDictionary)
        if addStatus == errSecSuccess {
            return
        }
        if addStatus == errSecDuplicateItem {
            let retryStatus = operations.update(baseQuery as CFDictionary, updateAttributes as CFDictionary)
            if retryStatus == errSecSuccess {
                return
            }
            throw CredentialStoreError.keychainFailure(operation: "update", status: retryStatus)
        }
        throw CredentialStoreError.keychainFailure(operation: "add", status: addStatus)
    }

    public func clear() throws {
        let status = operations.delete(baseQuery as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw CredentialStoreError.keychainFailure(operation: "delete", status: status)
        }
    }
}
