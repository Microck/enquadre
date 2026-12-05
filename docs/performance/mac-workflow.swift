import AppKit
import Foundation

let base = URL(fileURLWithPath: CommandLine.arguments[1])
let binary = base.appendingPathComponent("Enquadre.app/Contents/MacOS/Enquadre")
let output = base.appendingPathComponent(CommandLine.arguments.count > 2 ? CommandLine.arguments[2] : "workflow")
try FileManager.default.createDirectory(at: output, withIntermediateDirectories: false)
let board = NSPasteboard.general
let saved = (board.pasteboardItems ?? []).map { item in
    Dictionary(uniqueKeysWithValues: item.types.compactMap { type in item.data(forType: type).map { (type, $0) } })
}
let pointer = CGEvent(source: nil)!.location
let foreground = NSWorkspace.shared.frontmostApplication
let process = Process()
let input = Pipe()
process.executableURL = binary
process.arguments = ["--editor"]
process.environment = ProcessInfo.processInfo.environment.merging(["ENQUADRE_SETTINGS_DIR": output.appendingPathComponent("settings").path]) { _, new in new }
process.standardInput = input
let log = output.appendingPathComponent("editor.log")
FileManager.default.createFile(atPath: log.path, contents: nil)
process.standardError = try FileHandle(forWritingTo: log)
defer {
    if process.isRunning { process.terminate(); process.waitUntilExit() }
    board.clearContents()
    let restored = saved.map { values in
        let item = NSPasteboardItem()
        for (type, data) in values { item.setData(data, forType: type) }
        return item
    }
    board.writeObjects(restored)
    CGWarpMouseCursorPosition(pointer)
    foreground?.activate(options: [.activateIgnoringOtherApps])
}
func require(_ condition: Bool, _ message: String) throws {
    if !condition { throw NSError(domain: message, code: 1) }
}
func windows() -> [[String: Any]] {
    (CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]] ?? []).filter {
        ($0[kCGWindowOwnerPID as String] as? Int32) == process.processIdentifier
    }
}
func key(_ code: CGKeyCode, _ flags: CGEventFlags = []) {
    for down in [true, false] {
        let event = CGEvent(keyboardEventSource: nil, virtualKey: code, keyDown: down)!
        event.flags = flags
        event.postToPid(process.processIdentifier)
    }
    Thread.sleep(forTimeInterval: 0.15)
}
func mouse(_ kind: CGEventType, _ at: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: at, mouseButton: .left)!.post(tap: .cghidEventTap)
    Thread.sleep(forTimeInterval: 0.03)
}
try process.run()
Thread.sleep(forTimeInterval: 1)
try require(windows().isEmpty, "prepared editor became visible before handoff")
try require(NSRunningApplication(processIdentifier: process.processIdentifier)?.activationPolicy == .accessory, "prepared editor acquired a Dock icon")
var handoff = Data()
func put<T: FixedWidthInteger>(_ value: T) { var little = value.littleEndian; withUnsafeBytes(of: &little) { handoff.append(contentsOf: $0) } }
put(Int32(400)); put(Int32(300)); put(Int64(0))
let name = Data("Workflow".utf8); put(UInt32(name.count)); handoff.append(name)
put(UInt32(600)); put(UInt32(400))
for _ in 0..<(600 * 400) { handoff.append(contentsOf: [80, 130, 180, 255]) }
try input.fileHandleForWriting.write(contentsOf: handoff)
try input.fileHandleForWriting.close()
Thread.sleep(forTimeInterval: 2)
try require(NSRunningApplication(processIdentifier: process.processIdentifier)?.activationPolicy == .accessory, "shown editor acquired a Dock icon with default settings")
let window = try windows().first.map { $0 } ?? { throw NSError(domain: "no editor window", code: 1) }()
let bounds = CGRect(dictionaryRepresentation: window[kCGWindowBounds as String] as! CFDictionary)!
let center = CGPoint(x: bounds.midX, y: bounds.midY + 25)
key(32) // U selects Rectangle.
mouse(.mouseMoved, CGPoint(x: center.x - 100, y: center.y - 60))
mouse(.leftMouseDown, CGPoint(x: center.x - 100, y: center.y - 60))
for step in 1...20 {
    mouse(.leftMouseDragged, CGPoint(x: center.x - 100 + Double(step) * 10, y: center.y - 60 + Double(step) * 6))
}
mouse(.leftMouseUp, CGPoint(x: center.x + 100, y: center.y + 60))
Thread.sleep(forTimeInterval: 0.3)
let screenshot = Process(); screenshot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
screenshot.arguments = ["-x", "-l", String(window[kCGWindowNumber as String] as! Int), output.appendingPathComponent("editor.png").path]
try screenshot.run(); screenshot.waitUntilExit()
key(8, .maskCommand)
Thread.sleep(forTimeInterval: 1)
let image = board.readObjects(forClasses: [NSImage.self])?.first as? NSImage
let bitmap = image?.tiffRepresentation.flatMap(NSBitmapImageRep.init(data:))
try require(bitmap?.pixelsWide == 600 && bitmap?.pixelsHigh == 400, "copied dimensions changed")
var marked = 0
if let bitmap {
    for y in 0..<bitmap.pixelsHigh {
        for x in 0..<bitmap.pixelsWide {
            let color = bitmap.colorAt(x: x, y: y)!.usingColorSpace(.deviceRGB)!
            if color.redComponent > 0.6 && color.redComponent > color.blueComponent + 0.2 { marked += 1 }
        }
    }
    try bitmap.representation(using: .png, properties: [:])!.write(to: output.appendingPathComponent("copied.png"))
}
try require(marked > 100, "rectangle was absent from copied pixels")
key(53) // First Escape clears the selected annotation.
key(53) // The next Escape closes the editor.
Thread.sleep(forTimeInterval: 1)
try require(windows().isEmpty, "Escape did not close the editor")
try "prepared hidden/accessory; shown regular; keyboard rectangle; copied 600x400 with \(marked) marked pixels; Escape closed; clipboard and focus restored\n".write(to: output.appendingPathComponent("DONE"), atomically: true, encoding: .utf8)
