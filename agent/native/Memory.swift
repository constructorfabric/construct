import CryptoKit
import Foundation

enum VaultError: Error {
    case credentials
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
// device-bound key wraps individual image passwords. Re-enabling protection
// replaces the entire record, including the only copy of the wrapping key.
// The original user-presence credentials never change or leave the Keychain.
private struct Automatic: Codable {
    let wrapper: Credential
    var entries: [String: Data] = [:]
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

    mutating func add(_ password: Data, name: String, account: String) throws {
        let key = try wrapper.wrappingKey(account: account)
        guard let box = try AES.GCM.seal(password, using: key, authenticating: Data(name.utf8)).combined
        else { throw VaultError.credentials }
        entries[name] = box
    }

    func password(name: String, account: String) throws -> Data {
        guard let box = entries[name] else { throw VaultError.credentials }
        return try AES.GCM.open(AES.GCM.SealedBox(combined: box),
                                using: wrapper.wrappingKey(account: account),
                                authenticating: Data(name.utf8))
    }
}

private let spaces = ["work", "personal", "review"]
private let protectedRecord = Data("enabled".utf8)

private struct Policy {
    let account: String
    let status: String
    private let exists: Bool
    private var automatic: Automatic?

    init(root: URL) throws {
        let id = Data(SHA256.hash(data: Data(root.path.utf8))).base64EncodedString()
        account = id
        let data = try Keychain.read(id: id, space: "policy")
        exists = data != nil
        if let data, data != protectedRecord {
            automatic = try Automatic.read(data, account: id)
            status = "disabled"
        } else {
            // Existing volumes from before the Privacy screen still require
            // user presence. Offer the choice once, even on an upgrade.
            status = exists ? "enabled" : "unset"
        }
    }

    mutating func set(enabled: Bool, root: URL) throws {
        let prompt = Authorization(enabled ? "turn on memory protection" : "turn off memory protection")
        var next = enabled ? nil : try Automatic()
        var found = false
        for space in spaces {
            let image = root.appendingPathComponent("\(space).sparsebundle")
            guard FileManager.default.fileExists(atPath: image.path) else { continue }
            found = true
            // hdiutil isencrypted refuses an image that is already mounted.
            // Only use its public identifier from inside that mounted volume.
            let id: String
            if try device(image) != nil {
                let url = root.appendingPathComponent(space).appendingPathComponent(".image-id")
                guard let stored = UUID(uuidString: try String(contentsOf: url, encoding: .utf8))
                else { throw VaultError.image }
                id = stored.uuidString
            } else {
                id = try encryptedID(image)
            }
            let credential = try Credential.read(id: id, space: space)
            var password = try credential.password(space: space, authorization: prompt)
            defer { password.resetBytes(in: 0..<password.count) }
            try next?.add(password, name: "\(space)/\(id)", account: account)
        }
        // Only "Not now" on an empty, previously unconfigured install skips authentication.
        if !found && (enabled || status != "unset") { try Credential.confirm(prompt) }
        let record = try next?.encode(account: account) ?? protectedRecord
        guard getppid() == supervisor else { throw VaultError.credentials }
        try Keychain.write(record, id: account, space: "policy", replace: exists)
    }

    func password(id: String, space: String) throws -> Data {
        if let automatic {
            return try automatic.password(name: "\(space)/\(id)", account: account)
        }
        return try Credential.read(id: id, space: space).password(space: space)
    }

    mutating func add(_ password: Data, id: String, space: String) throws {
        guard var automatic else { return }
        try automatic.add(password, name: "\(space)/\(id)", account: account)
        try Keychain.write(automatic.encode(account: account), id: account, space: "policy", replace: true)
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

private func unlock(root: URL, space: String) throws {
    let fm = FileManager.default
    let image = root.appendingPathComponent("\(space).sparsebundle")
    let mount = root.appendingPathComponent(space)
    var policy = try Policy(root: root)
    var password = Data()
    defer { password.resetBytes(in: 0..<password.count) }
    let id: String
    if fm.fileExists(atPath: image.path) {
        id = try encryptedID(image)
        password = try policy.password(id: id, space: space)
    } else {
        let credential: Credential
        (credential, password) = try Credential.create(space: space, automatic: policy.status == "disabled")
        // Publish the empty image only after key storage succeeds. An interrupted
        // create can never replace an existing image or contain a user's data.
        let staging = root.appendingPathComponent("\(UUID().uuidString).sparsebundle")
        _ = try disk(["create", "-quiet", "-size", "1t", "-type", "SPARSEBUNDLE",
                      "-fs", "APFS", "-volname", "Construct Memory", "-encryption",
                      "AES-256", "-stdinpass", staging.path], password: password)
        id = try encryptedID(staging)
        try credential.store(id: id, space: space)
        try policy.add(password, id: id, space: space)
        try fm.moveItem(at: staging, to: image)
    }
    guard try encryptedID(image) == id else { throw VaultError.image }
    // Do not attach if the supervisor has gone away during the system dialog.
    guard getppid() == supervisor else { throw VaultError.image }
    _ = try disk(["attach", "-quiet", "-stdinpass", "-owners", "on", "-nobrowse",
                  "-noautoopen", "-mountpoint", mount.path, image.path], password: password)
    try Data(id.utf8).write(to: mount.appendingPathComponent(".image-id"), options: .atomic)
    // The authenticated first open is also the user's opt-in.
    if policy.status == "unset" {
        try Keychain.write(protectedRecord, id: policy.account, space: "policy", replace: false)
    }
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

private func serve(root: URL, space: String, opening: Bool) throws {
    let image = root.appendingPathComponent("\(space).sparsebundle")
    // A replacement supervisor must wait for the old watcher to finish
    // ejecting its disk before another unlock can attach the same image.
    let path = root.appendingPathComponent("\(space).lock").path
    let fd = open(path, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0o600)
    guard fd >= 0 else { throw VaultError.image }
    defer { close(fd) }
    for _ in 0..<100 {
        if flock(fd, LOCK_EX | LOCK_NB) == 0 { break }
        guard errno == EWOULDBLOCK else { throw VaultError.image }
        Thread.sleep(forTimeInterval: 0.1)
    }
    guard flock(fd, LOCK_EX | LOCK_NB) == 0 else { throw VaultError.image }
    if !opening { return try detach(image) }
    guard try device(image) == nil else { throw VaultError.image }
    do {
        try exclusive(root) { try unlock(root: root, space: space) }
        // Send only readiness, then watch the supervisor's lifetime pipe.
        // Ignore EPIPE on an interrupted unlock so we still reach detach.
        signal(SIGPIPE, SIG_IGN)
        guard getppid() == supervisor else { throw VaultError.image }
        try FileHandle.standardOutput.write(contentsOf: Data([1]))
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
                        var policy = try Policy(root: root)
                        try policy.set(enabled: args[3] == "enable", root: root)
                        print(try Policy(root: root).status)
                    }
                default: exit(EX_USAGE)
                }
            } else {
                guard spaces.contains(args[2]), ["open", "close"].contains(args[3]) else { exit(EX_USAGE) }
                try serve(root: root, space: args[2], opening: args[3] == "open")
            }
        } catch VaultError.image {
            exit(EX_IOERR)
        } catch {
            exit(EX_NOPERM)
        }
    }
}
