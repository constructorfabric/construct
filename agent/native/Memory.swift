import CryptoKit
import Foundation

enum VaultError: Error {
    case credentials
    case missingPolicy
    case policyUnavailable
    case image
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

// An automatic policy lives in a single atomic login Keychain item. A fresh
// device-bound key wraps the memory image password. Re-enabling protection
// replaces the entire record, including the only copy of the wrapping key.
// The user-presence credential remains available when protection resumes.
private struct Automatic: Codable {
    let wrapper: Credential
    private var entries: [String: Data] = [:]
    private var seal = Data()

    init() throws { wrapper = try Credential.wrappingCredential() }

    private func manifest() throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        return try encoder.encode(entries)
    }

    mutating func encode(account: String) throws -> Data {
        let key = try wrapper.wrappingKey(account: account)
        // Authenticate even an empty policy, before the first image exists.
        guard let tag = try AES.GCM.seal(Data(), using: key, authenticating: manifest()).combined
        else { throw VaultError.credentials }
        seal = tag
        return try JSONEncoder().encode(self)
    }

    static func read(_ data: Data, account: String) throws -> Self {
        let result = try JSONDecoder().decode(Self.self, from: data)
        let key = try result.wrapper.wrappingKey(account: account)
        _ = try AES.GCM.open(AES.GCM.SealedBox(combined: result.seal),
                             using: key, authenticating: result.manifest())
        return result
    }

    mutating func save(_ password: Data, id: String, account: String) throws {
        let name = "memory/\(id)"
        let key = try wrapper.wrappingKey(account: account)
        guard let box = try AES.GCM.seal(password, using: key, authenticating: Data(name.utf8)).combined
        else { throw VaultError.credentials }
        entries = [name: box]
    }

    func password(id: String, account: String) throws -> Data {
        let name = "memory/\(id)"
        guard let box = entries[name] else { throw VaultError.credentials }
        return try AES.GCM.open(AES.GCM.SealedBox(combined: box),
                                using: wrapper.wrappingKey(account: account),
                                authenticating: Data(name.utf8))
    }
}

private let imageName = "memory.sparsebundle"
private let protectedRecord = Data("enabled".utf8)

// Only the device-bound, encrypted Secure Enclave representation and a
// public peer go beside the disk. Never put the disk password or an
// automatic wrapping credential here. Use the disk UUID so a failed create
// cannot overwrite another image's credential.
private func credentialURL(_ root: URL, _ id: String) -> URL {
    root.appendingPathComponent("memory-\(id).key")
}

private func privateData(at url: URL) throws -> Data? {
    let fd = open(url.path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK)
    if fd < 0 && errno == ENOENT { return nil }
    guard fd >= 0 else { throw VaultError.credentials }
    let file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
    var info = stat()
    guard fstat(fd, &info) == 0, info.st_mode & S_IFMT == S_IFREG,
          info.st_uid == getuid(), info.st_mode & 0o077 == 0, info.st_nlink == 1,
          info.st_size > 0, info.st_size <= 16384,
          let data = try file.read(upToCount: Int(info.st_size)),
          data.count == info.st_size else { throw VaultError.credentials }
    return data
}

private func credential(_ root: URL, _ id: String) throws -> Credential {
    guard let data = try privateData(at: credentialURL(root, id)) else { throw VaultError.credentials }
    return try JSONDecoder().decode(Credential.self, from: data)
}

// The login Keychain outlives an uninstall. Only an existing markerless v2
// image can use the old path-based account. A fresh profile must never read
// that account, even when installed at exactly the same path.
private func policyAccount(_ root: URL, prepare: Bool) throws -> String? {
    let url = root.appendingPathComponent("profile-id")
    if let bytes = try privateData(at: url) {
        guard let value = String(data: bytes, encoding: .utf8),
              let id = UUID(uuidString: value), id.uuidString == value,
              id.uuid.6 >> 4 == 4, id.uuid.8 >> 6 == 2
        else { throw VaultError.credentials }
        return "profile/\(value)"
    }
    if FileManager.default.fileExists(atPath: root.appendingPathComponent(imageName).path) {
        return Data(SHA256.hash(data: Data(root.path.utf8))).base64EncodedString()
    }
    guard prepare else { return nil }
    // Only called under the policy lock and umask 077. Persist and validate
    // the identity before publishing an image or saving a preference.
    let value = UUID().uuidString
    let bytes = Data(value.utf8)
    try bytes.write(to: url, options: .withoutOverwriting)
    guard try privateData(at: url) == bytes else { throw VaultError.credentials }
    return "profile/\(value)"
}

private struct Policy {
    private let account: String?
    let status: String
    private let exists: Bool
    private var automatic: Automatic?

    init(root: URL, prepare: Bool = false) throws {
        account = try policyAccount(root, prepare: prepare)
        let data: Data?
        do {
            data = try account.flatMap { try Keychain.read(id: $0) }
        } catch VaultError.policyUnavailable {
            // An unreadable opt-out can never authorize automatic access.
            // Do not overwrite it or offer to skip authentication.
            exists = true
            status = "enabled"
            return
        }
        exists = data != nil
        if let data, let account, data != protectedRecord {
            automatic = try Automatic.read(data, account: account)
            status = "disabled"
        } else {
            // Protection is the default for any existing installation. Never
            // read the previous image or its login Keychain credentials.
            let hasImage = [root, root.deletingLastPathComponent()].contains {
                FileManager.default.fileExists(atPath: $0.appendingPathComponent(imageName).path)
            }
            status = exists || hasImage ? "enabled" : "unset"
        }
    }

    func set(enabled: Bool, root: URL) throws {
        guard let account else { throw VaultError.credentials }
        let prompt = Authorization(enabled ? "turn on memory protection" : "turn off memory protection")
        var next = enabled ? nil : try Automatic()
        let image = root.appendingPathComponent(imageName)
        if FileManager.default.fileExists(atPath: image.path) {
            // hdiutil isencrypted refuses an image that is already mounted.
            let id: String
            if try device(image) != nil {
                let url = root.appendingPathComponent("memory/.image-id")
                guard let stored = UUID(uuidString: try String(contentsOf: url, encoding: .utf8))
                else { throw VaultError.image }
                id = stored.uuidString
            } else {
                id = try encryptedID(image)
            }
            var password = try credential(root, id).password(authorization: prompt)
            defer { password.resetBytes(in: 0..<password.count) }
            try next?.save(password, id: id, account: account)
        } else if enabled || status != "unset" {
            // Only automatic setup of an empty profile skips authentication.
            try Credential.confirm(prompt)
        }
        let record = try next?.encode(account: account) ?? protectedRecord
        guard getppid() == supervisor else { throw VaultError.credentials }
        try Keychain.write(record, id: account, replace: exists)
    }

    func password(root: URL, id: String, requireAuthentication: Bool) throws -> Data {
        if !requireAuthentication, let automatic, let account {
            return try automatic.password(id: id, account: account)
        }
        return try credential(root, id).password()
    }

    func provision(_ password: Data, id: String) throws {
        guard automatic != nil else { return }
        guard let account else { throw VaultError.credentials }
        // A new profile gets a fresh wrapping key. Never carry passwords
        // from previous independent volumes into its automatic policy.
        var next = try Automatic()
        try next.save(password, id: id, account: account)
        try Keychain.write(next.encode(account: account), id: account, replace: true)
    }
}

// Serialize the creation of an automatic credential with policy changes.
// Never hold this lock for the lifetime of a mount.
private func exclusive<T>(_ root: URL, _ operation: () throws -> T) throws -> T {
    let path = root.appendingPathComponent("policy.lock").path
    let fd = open(path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600)
    guard fd >= 0 else { throw VaultError.image }
    defer { close(fd) }
    guard flock(fd, LOCK_EX | LOCK_NB) == 0 else { throw VaultError.image }
    return try operation()
}

// A timeout closes the supervisor's lease pipe even if it is still running.
// A simultaneous close during attach is handled by serve() after it finishes.
private func leaseActive() -> Bool {
    var input = pollfd(fd: STDIN_FILENO, events: Int16(POLLIN), revents: 0)
    return getppid() == supervisor && poll(&input, 1, 0) == 0
}

private func unlock(root: URL, requireAuthentication: Bool) throws -> Bool {
    let fm = FileManager.default
    let image = root.appendingPathComponent(imageName)
    let mount = root.appendingPathComponent("memory")
    let policy = try Policy(root: root, prepare: true)
    let protected = policy.status != "disabled"
    var password = Data()
    defer { password.resetBytes(in: 0..<password.count) }
    let id: String
    if fm.fileExists(atPath: image.path) {
        id = try encryptedID(image)
        password = try policy.password(root: root, id: id, requireAuthentication: requireAuthentication)
    } else {
        let credential: Credential
        (credential, password) = try Credential.create(automatic: !requireAuthentication && !protected)
        guard leaseActive() else { throw VaultError.image }
        // Publish the empty image only after key storage succeeds. An interrupted
        // create can never replace an existing image or contain a user's data.
        let staging = root.appendingPathComponent("\(UUID().uuidString).sparsebundle")
        _ = try disk(["create", "-quiet", "-size", "1t", "-type", "SPARSEBUNDLE",
                      "-fs", "APFS", "-volname", "Construct Memory", "-encryption",
                      "AES-256", "-stdinpass", staging.path], password: password)
        id = try encryptedID(staging)
        let url = credentialURL(root, id)
        let record = try JSONEncoder().encode(credential)
        try record.write(to: url, options: .withoutOverwriting)
        guard try Data(contentsOf: url) == record else { throw VaultError.credentials }
        try policy.provision(password, id: id)
        try fm.moveItem(at: staging, to: image)
    }
    guard try encryptedID(image) == id else { throw VaultError.image }
    // Do not attach if the supervisor has gone away during the system dialog.
    guard leaseActive() else { throw VaultError.image }
    _ = try disk(["attach", "-quiet", "-stdinpass", "-owners", "on", "-nobrowse",
                  "-noautoopen", "-mountpoint", mount.path, image.path], password: password)
    try Data(id.utf8).write(to: mount.appendingPathComponent(".image-id"), options: .atomic)
    return protected
}

// An unmounted APFS volume may still have an attached, unlocked backing
// device. Identify the whole disk by image path, even after a Finder unmount.
private func device(_ image: URL) throws -> String? {
    let data = try disk(["info", "-plist"])
    let plist = try PropertyListSerialization.propertyList(from: data, format: nil)
    guard let info = plist as? [String: Any], let images = info["images"] as? [[String: Any]]
    else { throw VaultError.image }
    for record in images {
        guard let path = record["image-path"] as? String,
              URL(fileURLWithPath: path).resolvingSymlinksInPath().path == image.path
        else { continue }
        guard let entries = record["system-entities"] as? [[String: Any]],
              let name = entries.first?["dev-entry"] as? String, name.hasPrefix("/dev/disk")
        else { throw VaultError.image }
        return name
    }
    return nil
}

private func detach(_ image: URL) throws {
    // Abrupt loss of the supervisor can precede exit of the agent or
    // PostgreSQL. Retry while they stop. Never force an unmount over writes.
    for _ in 0..<10 {
        guard let name = try device(image) else { return }
        do {
            _ = try disk(["detach", "-quiet", name])
        } catch {
            Thread.sleep(forTimeInterval: 0.5)
        }
    }
    if try device(image) != nil { throw VaultError.image }
}

private func serve(root: URL, action: String) throws {
    let image = root.appendingPathComponent(imageName)
    // A replacement supervisor must wait for the old watcher to finish
    // ejecting its disk before another unlock can attach the same image.
    let path = root.appendingPathComponent("memory.lock").path
    let fd = open(path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600)
    guard fd >= 0 else { throw VaultError.image }
    defer { close(fd) }
    for _ in 0..<100 {
        if flock(fd, LOCK_EX | LOCK_NB) == 0 { break }
        guard errno == EWOULDBLOCK else { throw VaultError.image }
        Thread.sleep(forTimeInterval: 0.1)
    }
    guard flock(fd, LOCK_EX | LOCK_NB) == 0 else { throw VaultError.image }
    if action == "close" { return try detach(image) }
    guard try device(image) == nil else { throw VaultError.image }
    do {
        let protected = try exclusive(root) {
            try unlock(root: root, requireAuthentication: action != "open-automatic")
        }
        // Report readiness with the policy observed under the lock. The
        // supervisor uses it for the settings display and inactivity timer.
        // Ignore EPIPE on an interrupted unlock so we still reach detach.
        signal(SIGPIPE, SIG_IGN)
        guard leaseActive() else { throw VaultError.image }
        try FileHandle.standardOutput.write(contentsOf: Data([protected ? 1 : 2]))
        _ = try FileHandle.standardInput.read(upToCount: 1)
    } catch {
        try detach(image)
        throw error
    }
    try detach(image)
}

private let supervisor = getppid()

@main
struct Memory {
    static func main() {
        let args = CommandLine.arguments
        guard supervisor > 1, args.count == 4, args[1].hasPrefix("/")
        else { exit(EX_USAGE) }
        umask(0o077)
        do {
            let root = URL(fileURLWithPath: args[1]).resolvingSymlinksInPath()
            if args[2] == "policy" {
                switch args[3] {
                case "status": print(try Policy(root: root).status)
                case "enable", "disable":
                    try exclusive(root) {
                        let policy = try Policy(root: root, prepare: true)
                        try policy.set(enabled: args[3] == "enable", root: root)
                        print(try Policy(root: root).status)
                    }
                default: exit(EX_USAGE)
                }
            } else {
                guard args[2] == "memory", ["open", "open-automatic", "close"].contains(args[3])
                else { exit(EX_USAGE) }
                try serve(root: root, action: args[3])
            }
        } catch VaultError.image {
            exit(EX_IOERR)
        } catch {
            exit(EX_NOPERM)
        }
    }
}
