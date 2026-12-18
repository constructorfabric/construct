// Runs once per unlock. Never print key bytes, errors from OS tools or paths.
// The command-line agent cannot use entitlement-based Keychain access when
// signed ad hoc (Apple TN3137). Put the user-presence constraint on a Secure
// Enclave key itself. The login Keychain holds only its device-bound opaque
// representation and a public peer, never a working disk password.
import CryptoKit
import Foundation
import LocalAuthentication
import Security

struct Credential: Codable {
    let enclave: Data
    let peer: Data

    static func generate() throws -> Self {
        guard SecureEnclave.isAvailable,
              let policy = SecAccessControlCreateWithFlags(
                  nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                  [.privateKeyUsage, .userPresence], nil
              ) else { throw VaultError.credentials }
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: policy)
        return Self(enclave: key.dataRepresentation,
                    peer: P256.KeyAgreement.PrivateKey().publicKey.x963Representation)
    }

    func password(space: String) throws -> Data {
        // A new context and a protected key operation even on first setup.
        // Do not reuse a fingerprint from device unlock or another space.
        let context = LAContext()
        defer { context.invalidate() }
        context.touchIDAuthenticationAllowableReuseDuration = 0
        // macOS prefixes the reason with the name of the requesting app.
        switch space {
        case "work": context.localizedReason = "unlock your Work memory"
        case "personal": context.localizedReason = "unlock your Personal memory"
        case "review": context.localizedReason = "unlock your earlier memory"
        default: throw VaultError.credentials
        }
        let key = try SecureEnclave.P256.KeyAgreement.PrivateKey(
            dataRepresentation: enclave, authenticationContext: context
        )
        let publicKey = try P256.KeyAgreement.PublicKey(x963Representation: peer)
        let secret = try key.sharedSecretFromKeyAgreement(with: publicKey)
        let password = secret.hkdfDerivedSymmetricKey(
            using: SHA256.self, salt: peer,
            sharedInfo: Data("cf.construct.memory.v1/\(space)".utf8), outputByteCount: 32
        )
        return password.withUnsafeBytes { Data($0).base64EncodedData() }
    }

    private static func query(id: String, space: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: "cf.construct.memory.v1.\(space)",
            kSecAttrAccount as String: id
        ]
    }

    func store(id: String, space: String) throws {
        var item = Self.query(id: id, space: space)
        item[kSecValueData as String] = try JSONEncoder().encode(self)
        // Verify a round trip before publishing an image that could become
        // the only copy of a migrated profile.
        guard SecItemAdd(item as CFDictionary, nil) == errSecSuccess,
              let saved = try? Self.read(id: id, space: space),
              saved.enclave == enclave, saved.peer == peer else {
            throw VaultError.credentials
        }
    }

    static func read(id: String, space: String) throws -> Self {
        var match = query(id: id, space: space)
        match[kSecReturnData as String] = true
        var result: CFTypeRef?
        guard SecItemCopyMatching(match as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data else { throw VaultError.credentials }
        return try JSONDecoder().decode(Self.self, from: data)
    }
}
