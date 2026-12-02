// Reads the text of screenshots with Apple Vision, the recognizer the Mac has built in.
//
//   swiftc -O scripts/reading-ways/ocr.swift -o ocr
//   ./ocr 0001.png 0002.png ...
//
// One JSON object a line for each file, in the order given:
//   {"file": "0001.png", "text": "...", "lines": 41, "cpu_ms": 612, "wall_ms": 655}
// `cpu_ms` is the processor time this process used for the file (user + system), `wall_ms`
// the time on the clock. The text is the recognized lines, from the top of the screen to the
// bottom. Nothing is written but those lines, and nothing leaves the Mac.

import Foundation
import Vision

func cpuMilliseconds() -> Double {
    var usage = rusage()
    getrusage(RUSAGE_SELF, &usage)
    let user = Double(usage.ru_utime.tv_sec) * 1000 + Double(usage.ru_utime.tv_usec) / 1000
    let system = Double(usage.ru_stime.tv_sec) * 1000 + Double(usage.ru_stime.tv_usec) / 1000
    return user + system
}

func emit(_ object: [String: Any]) {
    guard let data = try? JSONSerialization.data(withJSONObject: object, options: [.sortedKeys]),
        let line = String(data: data, encoding: .utf8)
    else { return }
    print(line)
}

func recognize(_ path: String) -> (text: String, lines: Int, error: String?) {
    let url = URL(fileURLWithPath: path)
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = true
    request.automaticallyDetectsLanguage = true
    let handler = VNImageRequestHandler(url: url, options: [:])
    do {
        try handler.perform([request])
    } catch {
        return ("", 0, "\(error)")
    }
    let found = (request.results ?? []).sorted {
        // The top of the picture has the larger y in Vision's coordinates.
        $0.boundingBox.midY > $1.boundingBox.midY
    }
    let lines = found.compactMap { $0.topCandidates(1).first?.string }
    return (lines.joined(separator: "\n"), lines.count, nil)
}

let files = Array(CommandLine.arguments.dropFirst())
if files.isEmpty {
    FileHandle.standardError.write("usage: ocr FILE.png...\n".data(using: .utf8)!)
    exit(2)
}
for file in files {
    let cpu0 = cpuMilliseconds()
    let wall0 = Date()
    let result = recognize(file)
    var object: [String: Any] = [
        "file": (file as NSString).lastPathComponent,
        "text": result.text,
        "lines": result.lines,
        "cpu_ms": Int((cpuMilliseconds() - cpu0).rounded()),
        "wall_ms": Int((Date().timeIntervalSince(wall0) * 1000).rounded()),
    ]
    if let error = result.error { object["error"] = error }
    emit(object)
}
