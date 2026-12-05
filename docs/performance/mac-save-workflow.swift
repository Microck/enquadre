import AppKit
import Foundation

let base = URL(fileURLWithPath: CommandLine.arguments[1])
let output = base.appendingPathComponent(CommandLine.arguments[2])
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: false)
let foreground = NSWorkspace.shared.frontmostApplication
let process = Process()
let input = Pipe()
process.executableURL = base.appendingPathComponent("Enquadre.app/Contents/MacOS/Enquadre")
process.arguments = ["--save"]
process.environment = ProcessInfo.processInfo.environment.merging([
    "ENQUADRE_SETTINGS_DIR": output.appendingPathComponent("settings").path
]) { _, new in new }
process.standardInput = input
let log = output.appendingPathComponent("save.log")
FileManager.default.createFile(atPath: log.path, contents: nil)
process.standardError = try FileHandle(forWritingTo: log)
defer {
    if process.isRunning { process.terminate(); process.waitUntilExit() }
    foreground?.activate(options: [.activateIgnoringOtherApps])
}
func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw NSError(domain: message, code: 1) }
}
try process.run()
var handoff = Data()
func put<T: FixedWidthInteger>(_ value: T) {
    var little = value.littleEndian
    withUnsafeBytes(of: &little) { handoff.append(contentsOf: $0) }
}
put(Int32(400)); put(Int32(300)); put(Int64(0))
let name = Data("Save workflow".utf8)
put(UInt32(name.count)); handoff.append(name)
put(UInt32(32)); put(UInt32(24))
for _ in 0..<(32 * 24) { handoff.append(contentsOf: [80, 130, 180, 255]) }
try input.fileHandleForWriting.write(contentsOf: handoff)
try input.fileHandleForWriting.close()
Thread.sleep(forTimeInterval: 3)
try require(process.isRunning, "save process exited before presenting its dialog")
try require(NSRunningApplication(processIdentifier: process.processIdentifier)?.activationPolicy == .accessory,
            "save dialog acquired a Dock icon with default settings")
let windows = (CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []).filter {
    ($0[kCGWindowOwnerPID as String] as? Int32) == process.processIdentifier
}
try require(!windows.isEmpty, "save dialog has no visible window")
NSRunningApplication(processIdentifier: process.processIdentifier)?.activate(options: [])
Thread.sleep(forTimeInterval: 0.3)
for down in [true, false] {
    CGEvent(keyboardEventSource: nil, virtualKey: 53, keyDown: down)!.post(tap: .cghidEventTap)
}
let deadline = Date().addingTimeInterval(5)
while process.isRunning && Date() < deadline { Thread.sleep(forTimeInterval: 0.1) }
try require(!process.isRunning && process.terminationStatus == 0, "Cancel did not close the save process cleanly")
try "Save dialog visible and accessory; Escape cancelled; process exited0; foreground restored\n"
    .write(to: output.appendingPathComponent("DONE"), atomically: true, encoding: .utf8)
