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
        try unlock(root: root, space: space)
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
        guard supervisor > 1, args.count == 4, args[1].hasPrefix("/"),
              ["work", "personal", "review"].contains(args[2]), ["open", "close"].contains(args[3])
        else { exit(EX_USAGE) }
        umask(0o077)
        do {
            let root = URL(fileURLWithPath: args[1]).resolvingSymlinksInPath()
            try serve(root: root, space: args[2], opening: args[3] == "open")
        } catch VaultError.image {
            exit(EX_IOERR)
        } catch {
            exit(EX_NOPERM)
        }
    }
}
