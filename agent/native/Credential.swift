// The command-line agent cannot rely on entitlement-based Data Protection
// Keychain access when signed ad hoc (Apple TN3137). Bind private operations
// to Secure Enclave access controls. The login Keychain holds only opaque
// device-bound key representations, public peers and encrypted data.
import CryptoKit
import Foundation
import LocalAuthentication
import Security

final class Authorization {
    let context = LAContext()

    init(_ reason: String) {
        context.touchIDAuthenticationAllowableReuseDuration = 0
        context.localizedFallbackTitle = "Use password instead"
        context.localizedReason = reason
    }

    deinit { context.invalidate() }
}

struct Credential: Codable {
    let enclave: Data
    let peer: Data

    private static func generate(protected: Bool) throws -> SecureEnclave.P256.KeyAgreement.PrivateKey {
        let flags: SecAccessControlCreateFlags =
            protected ? [.privateKeyUsage, .userPresence] : [.privateKeyUsage]
        guard SecureEnclave.isAvailable,
              let policy = SecAccessControlCreateWithFlags(
                  nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, flags, nil
              ) else { throw VaultError.credentials }
        return try SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: policy)
    }

    // The software peer is discarded after creation. For a new image when
    // protection is off, derive from its side of ECDH just this once. Every
    // later protected unlock uses the user-presence-bound enclave key.
    static func create(automatic: Bool) throws -> (Self, Data) {
        let key = try generate(protected: true)
        let peer = P256.KeyAgreement.PrivateKey()
        let saved = Self(enclave: key.dataRepresentation, peer: peer.publicKey.x963Representation)
        if automatic {
            let secret = try peer.sharedSecretFromKeyAgreement(with: key.publicKey)
            return (saved, saved.password(secret: secret))
        }
        return (saved, try saved.password())
    }

    static func wrappingCredential() throws -> Self {
        let key = try generate(protected: false)
        return Self(enclave: key.dataRepresentation,
                    peer: P256.KeyAgreement.PrivateKey().publicKey.x963Representation)
    }

    private func sharedSecret(context: LAContext) throws -> SharedSecret {
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            dataRepresentation: enclave, authenticationContext: context
        )
        let publicKey = try P256.KeyAgreement.PublicKey(x963Representation: peer)
        return try key.sharedSecretFromKeyAgreement(with: publicKey)
    }

    func wrappingKey(account: String) throws -> SymmetricKey {
        let context = LAContext()
        defer { context.invalidate() }
        context.interactionNotAllowed = true
        return try sharedSecret(context: context).hkdfDerivedSymmetricKey(
            using: SHA256.self, salt: peer,
            sharedInfo: Data("cf.construct.automatic.v1/\(account)".utf8), outputByteCount: 32
        )
    }

    private func password(secret: SharedSecret) -> Data {
        let password = secret.hkdfDerivedSymmetricKey(
            using: SHA256.self, salt: peer,
            sharedInfo: Data("cf.construct.memory.v1/memory".utf8), outputByteCount: 32
        )
        return password.withUnsafeBytes { Data($0).base64EncodedData() }
    }

    func password(authorization: Authorization? = nil) throws -> Data {
        // macOS prefixes the reason with the name of the requesting app.
        let prompt = authorization ?? Authorization("unlock your memory")
        return try withExtendedLifetime(prompt) {
            password(secret: try sharedSecret(context: prompt.context))
        }
    }

    func store(id: String) throws {
        try Keychain.write(JSONEncoder().encode(self), id: id, scope: "memory")
    }

    static func read(id: String) throws -> Self {
        guard let data = try Keychain.read(id: id, scope: "memory") else { throw VaultError.credentials }
        return try JSONDecoder().decode(Self.self, from: data)
    }

    // An explicit change before any image exists still needs user presence.
    static func confirm(_ prompt: Authorization) throws {
        let key = try generate(protected: true)
        let probe = Self(enclave: key.dataRepresentation,
                         peer: P256.KeyAgreement.PrivateKey().publicKey.x963Representation)
        _ = try probe.sharedSecret(context: prompt.context)
    }
}

enum Keychain {
    private static func query(id: String, scope: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "cf.construct.memory.v1.\(scope)",
            kSecAttrAccount as String: id,
            kSecAttrSynchronizable as String: false
        ]
    }

    static func write(_ data: Data, id: String, scope: String, replace: Bool = false) throws {
        var item = query(id: id, scope: scope)
        let value = [kSecValueData as String: data]
        let status: OSStatus
        if replace {
            status = SecItemUpdate(item as CFDictionary, value as CFDictionary)
        } else {
            item[kSecValueData as String] = data
            status = SecItemAdd(item as CFDictionary, nil)
        }
        // Verify the round trip before publishing an image or a policy.
        guard status == errSecSuccess, try read(id: id, scope: scope) == data
        else { throw VaultError.credentials }
    }

    static func read(id: String, scope: String) throws -> Data? {
        var match = query(id: id, scope: scope)
        match[kSecReturnData as String] = true
        var result: CFTypeRef?
        let status = SecItemCopyMatching(match as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw VaultError.credentials }
        return data
    }
}
