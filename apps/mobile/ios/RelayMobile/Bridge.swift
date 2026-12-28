import Foundation
import Security

struct RelayError: LocalizedError {
    let message: String
    init(_ message: String) { self.message = message }
    var errorDescription: String? { message }
}

struct RelayIdentity: Codable {
    let keyPem: String
    let certPem: String
}

/// Stores the device's private identity in the iOS Keychain.
enum IdentityStore {
    private static let service = "dev.relay.mobile.identity.v1"
    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: "controller"]
    }
    static func load() throws -> RelayIdentity {
        var lookup = query
        lookup[kSecReturnData as String] = true
        lookup[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(lookup as CFDictionary, &item)
        if status == errSecSuccess {
            guard let data = item as? Data else { throw RelayError("Invalid Keychain identity") }
            return try JSONDecoder().decode(RelayIdentity.self, from: data)
        }
        guard status == errSecItemNotFound else { throw RelayError("Keychain unavailable (\(status))") }
        let value = try RelayBridge.result(relay_mobile_generate_identity())
        guard let dict = value as? [String: String] else { throw RelayError("Invalid identity response") }
        let data = try JSONSerialization.data(withJSONObject: dict)
        let identity = try JSONDecoder().decode(RelayIdentity.self, from: data)
        var entry = query
        entry[kSecValueData as String] = data
        entry[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let added = SecItemAdd(entry as CFDictionary, nil)
        guard added == errSecSuccess else { throw RelayError("Could not save identity (\(added))") }
        return identity
    }
}

final class RelayBridge {
    private(set) var handle: UInt64 = 0

    static func result(_ pointer: UnsafeMutablePointer<CChar>?) throws -> Any {
        guard let pointer else { throw RelayError("Native Relay operation failed") }
        defer { relay_mobile_free_string(pointer) }
        let data = Data(bytes: pointer, count: strlen(pointer))
        guard let response = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw RelayError("Invalid native response")
        }
        if let message = response["error"] as? String { throw RelayError(message) }
        return response["ok"] ?? NSNull()
    }

    init(directory: URL) throws {
        let identity = try IdentityStore.load()
        let response = try identity.keyPem.withCString { key in
            try identity.certPem.withCString { cert in
                try directory.path.withCString { path in
                    try Self.result(relay_mobile_open(key, cert, path))
                }
            }
        }
        guard let data = response as? [String: Any], let id = data["handle"] as? NSNumber else {
            throw RelayError("Could not open Relay")
        }
        handle = id.uint64Value
    }

    /// Calls that may connect to a host must run on a worker queue.
    func call(_ command: [String: Any]) throws -> Any {
        let data = try JSONSerialization.data(withJSONObject: command)
        guard let json = String(data: data, encoding: .utf8) else { throw RelayError("Invalid command") }
        return try json.withCString { try Self.result(relay_mobile_call(handle, $0)) }
    }

    func take(_ kind: UInt32, session: String) -> Data? {
        var length = 0
        let pointer = session.withCString { relay_mobile_take(handle, $0, kind, &length) }
        guard let bytes = pointer, length > 0 else { return nil }
        defer { relay_mobile_free_bytes(bytes, length) }
        return Data(bytes: bytes, count: length)
    }

    deinit { if handle != 0 { relay_mobile_close(handle) } }
}