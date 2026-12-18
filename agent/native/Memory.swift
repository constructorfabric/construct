// Runs once per unlock. Never print key bytes, errors from OS tools or paths.
// The command-line agent cannot use entitlement-based Keychain access when
// signed ad hoc (Apple TN3137). Put the user-presence constraint on a Secure
// Enclave key itself. The login Keychain holds only its device-bound opaque
// representation and a public peer, never a working disk password.
import CryptoKit
import Foundation
import LocalAuthentication
import Security

enum VaultError: Error {
    case credentials
    case image
}

private struct Credential: Codable {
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
        context.localizedReason = "Unlock Construct \(space.capitalized) memory"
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
        guard SecItemAdd(item as CFDictionary, nil) == errSecSuccess else {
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

private func disk(_ arguments: [String], password: Data? = nil) throws -> Data {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/hdiutil")
    process.arguments = arguments
    let input = Pipe()
    let output = Pipe()
    process.standardInput = input
    process.standardOutput = output
    process.standardError = FileHandle.nullDevice
    try process.run()
    if let password { try input.fileHandleForWriting.write(contentsOf: password) }
    try input.fileHandleForWriting.close()
    let result = output.fileHandleForReading.readDataToEndOfFile()
    process.waitUntilExit()
    guard process.terminationStatus == 0 else { throw VaultError.image }
    return result
}

// Never let hdiutil silently attach an unencrypted replacement image.
private func encryptedID(_ image: URL) throws -> String {
    let data = try disk(["isencrypted", "-plist", image.path])
    let plist = try PropertyListSerialization.propertyList(from: data, format: nil)
    guard let fields = plist as? [String: Any], fields["encrypted"] as? Bool == true,
          let name = fields["uuid"] as? String, let id = UUID(uuidString: name)
    else { throw VaultError.image }
    return id.uuidString
}

private func unlock(root: URL, space: String) throws {
    let fm = FileManager.default
    let image = root.appendingPathComponent("\(space).sparsebundle")
    let mount = root.appendingPathComponent(space)
    var password: Data
    if fm.fileExists(atPath: image.path) {
        let credential = try Credential.read(id: encryptedID(image), space: space)
        password = try credential.password(space: space)
    } else {
        let credential = try Credential.generate()
        password = try credential.password(space: space)
        // Publish the empty image only after key storage succeeds. An interrupted
        // create can never replace an existing image or contain a user's data.
        let staging = root.appendingPathComponent("\(UUID().uuidString).sparsebundle")
        _ = try disk(["create", "-quiet", "-size", "1t", "-type", "SPARSEBUNDLE",
                      "-fs", "APFS", "-volname", "Construct Memory", "-encryption",
                      "AES-256", "-stdinpass", staging.path], password: password)
        try credential.store(id: encryptedID(staging), space: space)
        try fm.moveItem(at: staging, to: image)
    }
    defer { password.resetBytes(in: 0..<password.count) }
    // Do not attach if the supervisor has gone away during the system dialog.
    guard getppid() == supervisor else { throw VaultError.image }
    _ = try disk(["attach", "-quiet", "-stdinpass", "-owners", "on", "-nobrowse",
                  "-noautoopen", "-mountpoint", mount.path, image.path], password: password)
}

private let supervisor = getppid()
let args = CommandLine.arguments
guard supervisor > 1, args.count == 3, args[1].hasPrefix("/"),
      ["work", "personal", "review"].contains(args[2]) else { exit(EX_USAGE) }
umask(0o077)
do {
    try unlock(root: URL(fileURLWithPath: args[1]), space: args[2])
} catch VaultError.image {
    exit(EX_IOERR)
} catch {
    exit(EX_NOPERM)
}
