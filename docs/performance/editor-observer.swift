// mac-latency: the macOS counterpart of bench/latency (Windows).
//
// It times a screenshot tool's shortcut the same way: it presses the keys, then watches the
// frames the screen shows (through ScreenCaptureKit, the macOS frame stream) and stops at the
// first frame that shows the tool's capture screen: a new tool window over half the screen,
// with the frame that put it there found from the window-list polls around it (see
// pressRuns). The rule is the same for every tool. It also reads a tool's memory the way
// Activity Monitor's Memory column does (phys_footprint, summed over the tool's processes).
//
// It runs as an app bundle (MacBench.app, see build.sh) so macOS can grant it Screen Recording
// and Accessibility by itself; it writes its results to --out because `open` drops stdout.
//
//   perm                                         ask for both permissions, print their state
//   mem   --app <bundle>[,<bundle>] [--samples 12] [--interval 5] --out <file>
//   press --app <bundle>[,<bundle>] --keys cmd+shift+1 [--runs 21] [--gap 1500] [--trace] --out <file>
//   input --steps "keys:cmd+shift+1 wait:300 drag:500,300,900,600 keys:return" --out <file>
//                                                a scripted session for checking a capture screen
//                                                by hand; drag and click take points, top-left
//   clip  --out <file>                           the clipboard image's size in pixels, or none
//   editor --app <bundle> --keys <chord> --action release|overlay|thumbnail|keys [--runs 11] --out <file>
//   pattern --app <bundle> --keys <chord> [--runs 21] [--gap 1500] --out <file>
//                                                content-checked timing over the harness's own
//                                                test pattern (see patternRuns)
//
// --app lists the tool's .app bundles: every running process whose executable lives inside one
// of them counts as the tool, so helpers and a separate editor process are included.

import AppKit
import ApplicationServices
import QuartzCore
import CoreGraphics
import CoreMedia
import CoreVideo
import Darwin
import Foundation
import ScreenCaptureKit

// MARK: arguments and output

let argv = Array(CommandLine.arguments.dropFirst())
func opt(_ name: String) -> String? {
    guard let i = argv.firstIndex(of: "--\(name)"), i + 1 < argv.count else { return nil }
    return argv[i + 1]
}
let outPath = opt("out")
let outHandle: FileHandle? = outPath.map {
    FileManager.default.createFile(atPath: $0, contents: nil)
    return FileHandle(forWritingAtPath: $0)!
}
func emit(_ line: String) {
    print(line)
    outHandle?.write((line + "\n").data(using: .utf8)!)
}
func fail(_ message: String) -> Never {
    emit("{\"error\":\"\(message)\"}")
    exit(1)
}

// MARK: time

var timebase = mach_timebase_info_data_t()
mach_timebase_info(&timebase)
func ms(_ from: UInt64, _ to: UInt64) -> Double {
    Double(Int64(to) - Int64(from)) * Double(timebase.numer) / Double(timebase.denom) / 1e6
}
func sleepMs(_ n: Int) { usleep(useconds_t(n * 1000)) }

// MARK: the tool's processes

func toolPids(_ bundles: [String]) -> Set<pid_t> {
    let count = proc_listallpids(nil, 0)
    var pids = [pid_t](repeating: 0, count: Int(count) * 2)
    let n = proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size))
    var found = Set<pid_t>()
    var path = [CChar](repeating: 0, count: 4096)
    for pid in pids.prefix(Int(n)) where pid > 0 {
        guard proc_pidpath(pid, &path, UInt32(path.count)) > 0 else { continue }
        let p = String(cString: path)
        if bundles.contains(where: { p.hasPrefix($0 + "/") }) { found.insert(pid) }
    }
    return found
}

/// Activity Monitor's Memory column for one process, in bytes.
func footprint(_ pid: pid_t) -> UInt64 {
    var info = rusage_info_v4()
    let r = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) { proc_pid_rusage(pid, RUSAGE_INFO_V4, $0) }
    }
    return r == 0 ? info.ri_phys_footprint : 0
}

// MARK: windows

let displayBounds = CGDisplayBounds(CGMainDisplayID())

/// The tool's on-screen windows that cover at least half of the main display, by window number.
/// The same rule as the Windows harness: a capture screen is a window over (most of) the screen.
func largeWindows(_ pids: Set<pid_t>) -> Set<Int> {
    Set(visibleWindows().compactMap { window in
        guard pids.contains(window.pid) else { return nil }
        let rect = window.bounds.intersection(displayBounds)
        return rect.width * rect.height >= displayBounds.width * displayBounds.height / 2 ? window.id : nil
    })
}

// MARK: keys

let keyCodes: [String: CGKeyCode] = [
    "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11, "q": 12,
    "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21, "6": 22, "5": 23,
    "9": 25, "7": 26, "8": 28, "0": 29, "o": 31, "u": 32, "i": 34, "p": 35, "return": 36, "l": 37,
    "j": 38, "k": 40, "n": 45, "m": 46, "tab": 48, "space": 49, "esc": 53,
]
let modifiers: [String: (CGKeyCode, CGEventFlags)] = [
    "cmd": (55, .maskCommand), "shift": (56, .maskShift), "alt": (58, .maskAlternate), "ctrl": (59, .maskControl),
]

/// Presses a chord like cmd+shift+1 as a keyboard would: modifiers down, key down and up,
/// modifiers up. Returns the time just before the key went down.
@discardableResult
func press(_ chord: String, to pid: pid_t? = nil) -> UInt64 {
    func post(_ event: CGEvent) {
        if let pid { event.postToPid(pid) } else { event.post(tap: .cghidEventTap) }
    }
    let parts = chord.lowercased().split(separator: "+").map(String.init)
    let mods: [(CGKeyCode, CGEventFlags)] = parts.dropLast().map { name in
        guard let m = modifiers[name] else { fail("unknown modifier \(name)") }
        return m
    }
    guard let last = parts.last, let key = keyCodes[last] ?? CGKeyCode(last) else { fail("unknown key \(chord)") }
    let source = CGEventSource(stateID: .hidSystemState)
    var flags = CGEventFlags()
    for (code, flag) in mods {
        flags.insert(flag)
        let e = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: true)!
        e.flags = flags
        post(e)
    }
    let down = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: true)!
    let up = CGEvent(keyboardEventSource: source, virtualKey: key, keyDown: false)!
    down.flags = flags
    up.flags = flags
    let t = mach_absolute_time()
    post(down)
    post(up)
    for (code, flag) in mods.reversed() {
        flags.remove(flag)
        let e = CGEvent(keyboardEventSource: source, virtualKey: code, keyDown: false)!
        e.flags = flags
        post(e)
    }
    return t
}

// MARK: frames

/// Every frame the stream delivers that changed something: when it reached the screen (mach
/// time) and the share of the display its dirty rectangles cover.
/// One displayed frame: when it reached the screen, the share of the screen its dirty rectangles
/// cover, and for `pattern` runs the mean brightness (0-255) of the two probe areas.
struct Frame {
    let time: UInt64
    let area: Double
    var still = 0.0
    var moving = 0.0
}

final class FrameLog: NSObject, SCStreamOutput {
    private let lock = NSLock()
    private var frames: [Frame] = []
    let width: Int, height: Int
    /// Probe areas in stream pixels (top-left origin), set by `pattern`. Only the harness's own
    /// test pattern, or a tool's frozen copy of it, is ever under them.
    var probes: (still: CGRect, moving: CGRect)?

    init(width: Int, height: Int) { self.width = width; self.height = height }

    /// Mean of the green channel over `r`, every other pixel (BGRA frame).
    private func mean(_ buffer: CVPixelBuffer, _ r: CGRect) -> Double {
        let base = CVPixelBufferGetBaseAddress(buffer)!.assumingMemoryBound(to: UInt8.self)
        let stride = CVPixelBufferGetBytesPerRow(buffer)
        var sum = 0, n = 0
        for y in Swift.stride(from: Int(r.minY), to: Int(r.maxY), by: 2) {
            for x in Swift.stride(from: Int(r.minX), to: Int(r.maxX), by: 2) {
                sum += Int(base[y * stride + x * 4 + 1]); n += 1
            }
        }
        return n == 0 ? 0 : Double(sum) / Double(n)
    }

    func stream(_ stream: SCStream, didOutputSampleBuffer sb: CMSampleBuffer, of type: SCStreamOutputType) {
        guard type == .screen,
              let attachments = CMSampleBufferGetSampleAttachmentsArray(sb, createIfNecessary: false) as? [[SCStreamFrameInfo: Any]],
              let info = attachments.first,
              let raw = info[.status] as? Int, SCFrameStatus(rawValue: raw) == .complete,
              let time = info[.displayTime] as? UInt64 else { return }
        // Dirty rectangles can overlap; count their union on a 64 x 64 grid.
        let rects = (info[.dirtyRects] as? [NSDictionary] ?? []).compactMap { CGRect(dictionaryRepresentation: $0) }
        var grid = [Bool](repeating: false, count: 64 * 64)
        let sx = 64 / Double(width), sy = 64 / Double(height)
        for r in rects {
            let x0 = max(0, Int((r.minX * sx).rounded(.down))), x1 = min(64, Int((r.maxX * sx).rounded(.up)))
            let y0 = max(0, Int((r.minY * sy).rounded(.down))), y1 = min(64, Int((r.maxY * sy).rounded(.up)))
            guard x0 < x1, y0 < y1 else { continue }
            for y in y0..<y1 { for x in x0..<x1 { grid[y * 64 + x] = true } }
        }
        let area = Double(grid.filter { $0 }.count) / Double(64 * 64)
        var frame = Frame(time: time, area: area)
        if let p = probes, let buffer = CMSampleBufferGetImageBuffer(sb) {
            CVPixelBufferLockBaseAddress(buffer, .readOnly)
            frame.still = mean(buffer, p.still)
            frame.moving = mean(buffer, p.moving)
            CVPixelBufferUnlockBaseAddress(buffer, .readOnly)
        }
        lock.lock(); frames.append(frame); lock.unlock()
    }

    var count: Int { lock.lock(); defer { lock.unlock() }; return frames.count }
    func since(_ index: Int) -> [Frame] {
        lock.lock(); defer { lock.unlock() }
        return index < frames.count ? Array(frames[index...]) : []
    }
}

func startStream(including pids: Set<pid_t>? = nil, probes: (CGRect, CGRect)? = nil) async throws -> (SCStream, FrameLog) {
    let content = try await SCShareableContent.excludingDesktopWindows(false, onScreenWindowsOnly: true)
    guard let display = content.displays.first(where: { $0.displayID == CGMainDisplayID() }) else { fail("no main display") }
    let config = SCStreamConfiguration()
    // A quarter of the display's size in points is plenty for dirty rectangles and keeps the
    // stream cheap; the frame timing does not depend on the size.
    config.width = display.width / 4
    config.height = display.height / 4
    config.minimumFrameInterval = CMTime(value: 1, timescale: 240)
    config.showsCursor = false
    config.queueDepth = 8
    config.pixelFormat = kCVPixelFormatType_32BGRA
    let log = FrameLog(width: config.width, height: config.height)
    if let (still, moving) = probes {
        let scale = CGAffineTransform(scaleX: Double(log.width) / displayBounds.width, y: Double(log.height) / displayBounds.height)
        log.probes = (still.applying(scale), moving.applying(scale))
    }
    let filter: SCContentFilter
    if let pids {
        filter = SCContentFilter(display: display, including: content.applications.filter { pids.contains($0.processID) }, exceptingWindows: [])
    } else {
        filter = SCContentFilter(display: display, excludingWindows: [])
    }
    let stream = SCStream(filter: filter, configuration: config, delegate: nil)
    try stream.addStreamOutput(log, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames", qos: .userInteractive))
    try await stream.startCapture()
    return (stream, log)
}

// MARK: commands

func perm() {
    let ax = AXIsProcessTrustedWithOptions([kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary)
    let screen = CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess()
    emit("{\"accessibility\":\(ax),\"screen_recording\":\(screen)}")
}

func mem(_ bundles: [String]) {
    let samples = Int(opt("samples") ?? "12")!, interval = Int(opt("interval") ?? "5")!
    for i in 0..<samples {
        let pids = toolPids(bundles)
        let mb = Double(pids.map(footprint).reduce(0, +)) / 1_048_576
        emit(String(format: "{\"sample\":%d,\"processes\":%d,\"mb\":%.1f}", i, pids.count, mb))
        if i + 1 < samples { sleepMs(interval * 1000) }
    }
}

func pressRuns(_ bundles: [String]) async throws {
    guard let keys = opt("keys") else { fail("--keys is required") }
    let runs = Int(opt("runs") ?? "21")!, gap = Int(opt("gap") ?? "1500")!
    let trace = argv.contains("--trace")
    guard AXIsProcessTrusted() else { fail("accessibility not granted") }
    let (stream, log) = try await startStream()
    defer { Task { try? await stream.stopCapture() } }
    // The pointer rests mid-screen, as a person's would; tools that snap to windows see the desktop.
    CGWarpMouseCursorPosition(CGPoint(x: displayBounds.midX, y: displayBounds.midY))
    let threshold = 0.25

    for run in 0..<runs {
        // Wait until the screen is quiet: no frame changing a quarter of it for 300 ms (5 s at most).
        let quietStart = mach_absolute_time()
        var lastBig = mach_absolute_time()
        var seen = log.count
        while ms(lastBig, mach_absolute_time()) < 300 && ms(quietStart, mach_absolute_time()) < 5000 {
            for f in log.since(seen) where f.area >= threshold { lastBig = mach_absolute_time() }
            seen = log.count
            sleepMs(10)
        }
        let before = largeWindows(toolPids(bundles))
        let firstFrame = log.count
        let pressed = press(keys)
        // One rule for every tool. The screen is quiet before the press, so the capture screen
        // shows as the first frame after it that changes at least a quarter of the screen,
        // provided the tool then lists a new window covering half the display (alpha > 0)
        // within 5 s. The window list itself can't time it: it lags the screen by different
        // amounts per app (Shottr's window is listed ~25 ms after it is drawn, enquadre's
        // before). A capture screen that never changes a quarter of the screen (no darkening)
        // is timed by when its window is listed.
        var lastHidden = pressed
        var shown: UInt64?
        while ms(pressed, mach_absolute_time()) < 5000 && shown == nil {
            let polled = mach_absolute_time()
            if largeWindows(toolPids(bundles)).subtracting(before).isEmpty {
                lastHidden = polled
                sleepMs(1)
            } else {
                shown = polled
            }
        }
        // Frames reach the stream a little after they are displayed.
        if shown != nil { sleepMs(150) }
        let frames = log.since(firstFrame)
        if trace {
            for f in frames {
                FileHandle.standardError.write(String(format: "  run %d  %.1f ms  area %.0f%%  after-hidden %@\n", run, ms(pressed, f.time), f.area * 100, f.time >= lastHidden ? "yes" : "no").data(using: .utf8)!)
            }
            if let s = shown {
                FileHandle.standardError.write(String(format: "  run %d  last hidden poll %.1f ms, shown poll %.1f ms\n", run, ms(pressed, lastHidden), ms(pressed, s)).data(using: .utf8)!)
            }
        }
        // Nothing reacts to a key in under 15 ms: an earlier frame is left over from before the press.
        let candidates = frames.filter { ms(pressed, $0.time) > 15 }
        var result: Double?
        var how = ""
        if let s = shown {
            if let f = candidates.first(where: { $0.area >= threshold }) {
                result = ms(pressed, f.time); how = "frame"
            } else {
                result = ms(pressed, s); how = "window, no frame"
            }
        }
        sleepMs(400)
        press("esc")
        // Make sure the capture screen is gone before the next run: one left open would answer
        // the next press at once. Escape goes to the focused app, which is not always the tool,
        // so it is pressed again after a while.
        var closed = "escape"
        for attempt in 0..<30 {
            sleepMs(100)
            if largeWindows(toolPids(bundles)).subtracting(before).isEmpty { break }
            if attempt == 5 || attempt == 15 { press("esc"); closed = "escape-again" }
            if attempt == 29 { closed = "still-open" }
        }
        if let r = result {
            emit(String(format: "{\"run\":%d,\"pressedTicks\":%llu,\"ms\":%.1f,\"how\":\"%@\",\"unlisted_until\":%.1f,\"closed\":\"%@\"}", run, pressed, r, how, ms(pressed, lastHidden), closed))
        } else {
            emit("{\"run\":\(run),\"miss\":true,\"closed\":\"\(closed)\"}")
        }
        sleepMs(gap)
    }
}

/// Moves the pointer to `p` (points, top-left origin) as a mouse would, optionally with the
/// button held.
func mouse(_ type: CGEventType, _ p: CGPoint) {
    let button: CGMouseButton = .left
    CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: type, mouseCursorPosition: p, mouseButton: button)!
        .post(tap: .cghidEventTap)
}

func input() {
    guard let steps = opt("steps") else { fail("--steps is required") }
    guard AXIsProcessTrusted() else { fail("accessibility not granted") }
    for step in steps.split(separator: " ") {
        let parts = step.split(separator: ":", maxSplits: 1).map(String.init)
        let value = parts.count > 1 ? parts[1] : ""
        let numbers = value.split(separator: ",").compactMap { Double($0) }
        switch parts[0] {
        case "keys": press(value)
        case "wait": sleepMs(Int(value) ?? 0)
        case "click" where numbers.count == 2:
            let p = CGPoint(x: numbers[0], y: numbers[1])
            mouse(.mouseMoved, p); sleepMs(50)
            mouse(.leftMouseDown, p); sleepMs(30); mouse(.leftMouseUp, p)
        case "drag" where numbers.count == 4:
            let (a, b) = (CGPoint(x: numbers[0], y: numbers[1]), CGPoint(x: numbers[2], y: numbers[3]))
            mouse(.mouseMoved, a); sleepMs(50)
            mouse(.leftMouseDown, a)
            // Intermediate moves, as a hand would make, so the drag is seen as one.
            for i in 1...20 {
                let t = Double(i) / 20
                mouse(.leftMouseDragged, CGPoint(x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t))
                sleepMs(10)
            }
            mouse(.leftMouseUp, b)
        default: fail("bad step \(step)")
        }
        sleepMs(100)
    }
    emit("{\"done\":true}")
}

func clip() {
    guard let image = NSPasteboard.general.readObjects(forClasses: [NSImage.self])?.first as? NSImage,
          let rep = image.representations.first else { return emit("{\"image\":null}") }
    emit("{\"image\":[\(rep.pixelsWide),\(rep.pixelsHigh)]}")
}

struct VisibleWindow {
    let id: Int
    let pid: pid_t
    let bounds: CGRect
    let title: String
}

func visibleWindows() -> [VisibleWindow] {
    let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
    return list.compactMap { w in
        guard let id = w[kCGWindowNumber as String] as? Int,
              let pid = w[kCGWindowOwnerPID as String] as? pid_t,
              let dict = w[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: dict),
              (w[kCGWindowAlpha as String] as? Double ?? 1) > 0,
              // Window Server draws the menu bar and the camera/microphone privacy dot above every
              // window. They are system overlays, not windows that cover the pattern or a tool's editor.
              w[kCGWindowOwnerName as String] as? String != "Window Server",
              rect.intersects(displayBounds), rect.width > 1, rect.height > 1 else { return nil }
        return VisibleWindow(id: id, pid: pid, bounds: rect, title: w[kCGWindowName as String] as? String ?? "")
    }
}

// ksnip on macOS has no global hotkey. Record its native region command separately.
func startCapture(_ keys: String) throws -> UInt64 {
    if let command = opt("capture-url"), let url = URL(string: command) {
        let start = mach_absolute_time()
        guard DispatchQueue.main.sync(execute: { NSWorkspace.shared.open(url) }) else {
            fail("capture URL failed to open")
        }
        return start
    }
    guard let executable = opt("run") else { return press(keys) }
    let process = Process()
    process.executableURL = URL(fileURLWithPath: executable)
    process.arguments = ["-r"]
    let start = mach_absolute_time()
    try process.run()
    return start
}

func editorRun(_ run: Int, _ bundles: [String], _ keys: String, _ pattern: NSWindow, _ log: FrameLog, _ streamedPids: Set<pid_t>) throws {
    func owned() -> [VisibleWindow] {
        let pids = toolPids(bundles)
        return visibleWindows().filter { pids.contains($0.pid) }
    }
    func memory() -> Double { Double(toolPids(bundles).map(footprint).reduce(0, +)) / 1_048_576 }
    let before = Set(owned().map(\.id))
    let action = opt("action") ?? "release"
    let minWidth = Double(opt("editor-min-width") ?? "") ?? 280
    let minHeight = Double(opt("editor-min-height") ?? "") ?? 220
    let pressed = try startCapture(keys)
    var capture: VisibleWindow?
    while ms(pressed, mach_absolute_time()) < 5000 {
        if let front = visibleWindows().first, !before.contains(front.id),
           toolPids(bundles).contains(front.pid),
           front.bounds.intersection(displayBounds).width * front.bounds.intersection(displayBounds).height >= displayBounds.width * displayBounds.height / 2 {
            capture = front
            break
        }
        sleepMs(2)
    }
    guard let capture else { fail("no new tool capture window") }
    sleepMs(500)
    guard visibleWindows().first?.id == capture.id else { fail("capture lost foreground") }
    func point(_ fraction: Double) -> CGPoint { CGPoint(x: displayBounds.width * fraction, y: displayBounds.height * fraction) }
    mouse(.mouseMoved, point(0.3)); sleepMs(50)
    mouse(.leftMouseDown, point(0.3))
    for step in 1...10 {
        sleepMs(15); mouse(.leftMouseDragged, point(0.3 + Double(step) * 0.03))
    }
    sleepMs(30)
    // Keep the opaque cover raised across release: some tools capture on mouse-up.
    let preReleaseWindows = owned()
    var up = before.union(preReleaseWindows.map(\.id))
    var asked = mach_absolute_time()
    mouse(.leftMouseUp, point(0.6))
    if opt("onboard-shottr") != nil {
        sleepMs(900)
        guard let dialog = owned().first(where: {
            !up.contains($0.id) && $0.bounds.width == 260 && $0.bounds.height == 284
        }) else { fail("Shottr first-capture choice not found") }
        let app = AXUIElementCreateApplication(dialog.pid)
        func attr(_ item: AXUIElement, _ key: String) -> CFTypeRef? {
            var value: CFTypeRef?
            return AXUIElementCopyAttributeValue(item, key as CFString, &value) == .success ? value : nil
        }
        func editorButton(_ item: AXUIElement, depth: Int) -> AXUIElement? {
            guard depth < 10 else { return nil }
            let role = attr(item, kAXRoleAttribute) as? String
            let title = attr(item, kAXTitleAttribute) as? String
            let description = attr(item, kAXDescriptionAttribute) as? String
            if role == kAXButtonRole, title == "Open Editor" || description == "Open Editor" { return item }
            let children = attr(item, kAXChildrenAttribute) as? [AXUIElement] ?? []
            return children.lazy.compactMap { editorButton($0, depth: depth + 1) }.first
        }
        let windows = attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
        let buttons = windows.compactMap { editorButton($0, depth: 0) }
        guard buttons.count == 1, AXUIElementPerformAction(buttons[0], kAXPressAction as CFString) == .success else {
            fail("Shottr Open Editor accessibility action missing")
        }
        sleepMs(750)
        fputs("Shottr setup finished; owned windows \(owned().map { $0.bounds })\n", stderr)
        fail("untimed Shottr setup")
    }
    let editing: VisibleWindow
    var sampleFrom = asked
    var latency = "null"
    var method = "overlay"
    if action == "overlay" {
        editing = capture
    } else {
        if action == "cleanshot-annotate" {
            let released = asked
            var preview: VisibleWindow?
            while ms(released, mach_absolute_time()) < 3000 {
                preview = owned().first { $0.bounds == CGRect(x: 0, y: 33, width: 308, height: 949) }
                if preview != nil { break }
                sleepMs(5)
            }
            guard let preview else { fail("CleanShot preview wrapper missing") }
            let hover = CGPoint(x: 124, y: 815)
            let annotate = CGPoint(x: 56, y: 866)
            guard visibleWindows().first(where: { $0.bounds.contains(hover) })?.id == preview.id else { fail("CleanShot preview covered") }
            mouse(.mouseMoved, hover); sleepMs(250)
            guard visibleWindows().first(where: { $0.bounds.contains(annotate) })?.id == preview.id else { fail("CleanShot Annotate control covered") }
            up.formUnion(owned().map(\.id))
            mouse(.mouseMoved, annotate); sleepMs(50)
            mouse(.leftMouseDown, annotate); sleepMs(30)
            asked = mach_absolute_time()
            mouse(.leftMouseUp, annotate)
        } else if action == "thumbnail" {
            let released = asked
            var thumbnail: VisibleWindow?
            while ms(released, mach_absolute_time()) < 3000 {
                thumbnail = owned().first { !up.contains($0.id) && $0.bounds.width >= 80 && $0.bounds.height >= 50 &&
                    $0.bounds.width < displayBounds.width / 3 && $0.bounds.height < displayBounds.height / 3 }
                if thumbnail != nil { break }; sleepMs(5)
            }
            guard let thumbnail else { fail("no preview thumbnail") }
            let point = CGPoint(x: thumbnail.bounds.midX, y: thumbnail.bounds.midY)
            mouse(.mouseMoved, point); sleepMs(50)
            guard visibleWindows().first(where: { $0.bounds.contains(point) })?.id == thumbnail.id else { fail("preview covered") }
            up.formUnion(owned().map(\.id))
            mouse(.leftMouseDown, point); sleepMs(30)
            asked = mach_absolute_time()
            mouse(.leftMouseUp, point)
        } else if action != "release" {
            sleepMs(400)
            let steps = action.split(separator: ",")
            for (i, key) in steps.enumerated() {
                guard let front = visibleWindows().first, toolPids(bundles).contains(front.pid) else { fail("capture lost foreground") }
                up.formUnion(owned().map(\.id))
                asked = press(String(key), to: front.pid)
                if i + 1 < steps.count { sleepMs(150) }
            }
        }
        var editorWindow: VisibleWindow?
        while ms(asked, mach_absolute_time()) < 10000 {
            if let candidate = owned().first(where: { item in
                guard item.bounds.width >= minWidth, item.bounds.height >= minHeight else { return false }
                if action == "cleanshot-annotate", item.title != "CleanShot" { return false }
                if !up.contains(item.id) { return true }
                guard opt("shottr-resize") != nil, !before.contains(item.id), item.bounds.width >= 800,
                      let previous = preReleaseWindows.first(where: { $0.id == item.id }) else { return false }
                return previous.bounds.width < 800 && previous.bounds != item.bounds
            }) {
                // The tool has created the editor. Only now may it uncover the saved crop.
                editorWindow = candidate
                break
            }
            sleepMs(1)
        }
        guard let editorWindow else { fail("no new editor window") }
        editing = editorWindow
        let shown = mach_absolute_time()
        let presented = shown
        method = "window"
        sampleFrom = presented
        latency = String(format: "%.1f", ms(asked, presented))
    }
    // The cover protects capture contents through selection. Once the editor is registered,
    // uncover it so occlusion cannot suppress rendering during the editing-memory sample.
    DispatchQueue.main.sync { pattern.orderOut(nil) }
    sleepMs(max(0, Int(3000 - ms(sampleFrom, mach_absolute_time()))))
    guard owned().contains(where: { $0.id == editing.id }) else { fail("editing window closed before memory sampling") }
    let editingMB = memory()
    DispatchQueue.main.sync { pattern.orderOut(nil) }
    let closeKey = opt("close-key") ?? (action == "overlay" ? "esc" : "cmd+w")
    if closeKey == "ax-close" {
        let app = AXUIElementCreateApplication(editing.pid)
        func attr(_ item: AXUIElement, _ key: String) -> CFTypeRef? {
            var value: CFTypeRef?
            return AXUIElementCopyAttributeValue(item, key as CFString, &value) == .success ? value : nil
        }
        let windows = attr(app, kAXWindowsAttribute) as? [AXUIElement] ?? []
        let matches = windows.filter { window in
            guard let raw = attr(window, kAXPositionAttribute), CFGetTypeID(raw) == AXValueGetTypeID() else { return false }
            var p = CGPoint.zero
            guard AXValueGetValue(raw as! AXValue, .cgPoint, &p),
                  let sizeValue = attr(window, kAXSizeAttribute), CFGetTypeID(sizeValue) == AXValueGetTypeID()
            else { return false }
            var size = CGSize.zero
            return AXValueGetValue(sizeValue as! AXValue, .cgSize, &size)
                && abs(p.x - editing.bounds.minX) <= 12 && abs(p.y - editing.bounds.minY) <= 12
                && abs(size.width - editing.bounds.width) <= 20 && abs(size.height - editing.bounds.height) <= 20
        }
        if matches.count == 1, let raw = attr(matches[0], kAXCloseButtonAttribute),
           CFGetTypeID(raw) == AXUIElementGetTypeID() {
            let status = AXUIElementPerformAction(raw as! AXUIElement, kAXPressAction as CFString)
            fputs("AX close status \(status.rawValue) for \(editing.bounds)\n", stderr)
            guard status == .success else { fail("AX close failed") }
        } else {
            fputs("No unique AX close for \(editing.bounds); AX windows \(windows.count); matches \(matches.count); owned \(owned().map { $0.bounds })\n", stderr)
            fail("editor close control could not be identified")
        }
    } else {
        press(closeKey, to: editing.pid)
    }
    let closing = mach_absolute_time()
    while owned().contains(where: { $0.id == editing.id }) && ms(closing, mach_absolute_time()) < 5000 { sleepMs(25) }
    guard !owned().contains(where: { $0.id == editing.id }) else { fail("editing window still open") }
    sleepMs(3000)
    let afterMB = memory()
    if action == "cleanshot-annotate", let preview = owned().first(where: {
        $0.bounds == CGRect(x: 0, y: 33, width: 308, height: 949)
    }) {
        let hover = CGPoint(x: 124, y: 815)
        let close = CGPoint(x: 56, y: 778)
        guard visibleWindows().first(where: { $0.bounds.contains(hover) })?.id == preview.id else { fail("CleanShot preview covered at cleanup") }
        mouse(.mouseMoved, hover); sleepMs(250)
        guard visibleWindows().first(where: { $0.bounds.contains(close) })?.id == preview.id else { fail("CleanShot preview close control covered") }
        mouse(.mouseMoved, close); sleepMs(60)
        mouse(.leftMouseDown, close); sleepMs(30); mouse(.leftMouseUp, close)
        let cleanup = mach_absolute_time()
        while owned().contains(where: { $0.id == preview.id }) && ms(cleanup, mach_absolute_time()) < 3500 { sleepMs(25) }
        guard !owned().contains(where: { $0.id == preview.id }) else { fail("CleanShot preview remains after cleanup") }
    }
    emit(String(format: "{\"run\":%d,\"ms\":%@,\"how\":\"%@\",\"editor_mb\":%.1f,\"after_mb\":%.1f,\"closed\":true}", run, latency, method, editingMB, afterMB))
}

/// The content-checked timing. The harness covers the whole screen with its own test pattern
/// (above the menu bar and Dock, below capture screens): a still gray area and a square that
/// changes brightness every frame. It presses the tool's keys and reads only two probe areas of
/// each frame, so nothing of the owner's screen is ever read. Per press it reports:
/// - `appear`: the first frame where the still area changed (a capture screen drew over it);
/// - `frozen`: the first frame from which the moving square stopped changing for good, which is
///   when a frozen copy of the screen covers it. A capture screen drawn over the live screen
///   never freezes it.
/// The frozen moment is the one comparable across tools: it is when the frozen screenshot shows.
func patternRuns(_ bundles: [String], editor: Bool) async throws {
    guard let keys = opt("keys") else { fail("--keys is required") }
    let runs = Int(opt("runs") ?? (editor ? "11" : "21"))!, gap = Int(opt("gap") ?? "1500")!
    guard AXIsProcessTrusted() else { fail("accessibility not granted") }
    let screen = displayBounds
    // Probe areas in points, vertically centered so AppKit's flipped origin doesn't matter.
    let moving = CGRect(x: screen.width * 0.15, y: screen.height * 0.4, width: screen.width * 0.2, height: screen.height * 0.2)
    let still = CGRect(x: screen.width * 0.6, y: screen.height * 0.4, width: screen.width * 0.25, height: screen.height * 0.2)
    let window: NSWindow = DispatchQueue.main.sync {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        let frame = NSScreen.main!.frame
        let window = NSWindow(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: false)
        window.isOpaque = true
        // No open animation: macOS zooms new windows in from about 98%, which would leave the
        // screen edges uncovered when the coverage check runs.
        window.animationBehavior = .none
        // Above the menu bar and the Dock (24, 20), below capture screens (1000 and up).
        window.level = NSWindow.Level(rawValue: 25)
        window.collectionBehavior = [.canJoinAllSpaces, .stationary]
        let view = NSView(frame: NSRect(origin: .zero, size: frame.size))
        view.wantsLayer = true
        view.layer!.backgroundColor = CGColor(gray: 0.5, alpha: 1)
        let square = CALayer()
        square.frame = moving
        square.backgroundColor = CGColor(gray: 0.2, alpha: 1)
        // Runs in the window server, so it keeps changing every frame on its own.
        let flicker = CABasicAnimation(keyPath: "backgroundColor")
        flicker.fromValue = CGColor(gray: 0.2, alpha: 1)
        flicker.toValue = CGColor(gray: 0.8, alpha: 1)
        flicker.duration = 0.1
        flicker.autoreverses = true
        flicker.repeatCount = .infinity
        square.add(flicker, forKey: "flicker")
        view.layer!.addSublayer(square)
        window.contentView = view
        window.orderFrontRegardless()
        return window
    }
    defer { DispatchQueue.main.sync { window.orderOut(nil) } }
    // The pointer rests low on the screen, away from the probes and any magnifier near them.
    let originalPointer = CGEvent(source: nil)?.location
    defer { if let originalPointer { CGWarpMouseCursorPosition(originalPointer) } }
    CGWarpMouseCursorPosition(CGPoint(x: screen.midX, y: screen.height * 0.85))
    func checkCoverage() {
        guard CGDisplayIsAsleep(CGMainDisplayID()) == 0 else { fail("display is asleep") }
        let screens = DispatchQueue.main.sync(execute: { NSScreen.screens.count })
        guard screens == 1 else { fail("\(screens) displays are active") }
        let first = visibleWindows().first
        guard let first, first.id == DispatchQueue.main.sync(execute: { window.windowNumber }), first.bounds.equalTo(screen) else {
            let owner = first.flatMap { NSRunningApplication(processIdentifier: $0.pid)?.localizedName } ?? "nothing"
            fail("pattern does not cover the display: top window belongs to \(owner), bounds \(first?.bounds ?? .zero), screen \(screen)")
        }
    }
    checkCoverage()
    let tool = toolPids(bundles)
    // Capture runs record the whole display, as on 29 November: with a filter of only the tool's and
    // the harness's windows, Shottr's and CleanShot's capture screens never showed in the stream.
    // Only the two probe areas, both inside the harness's own pattern, are read from each frame.
    let (stream, log) = try await startStream(including: editor ? tool.union([getpid()]) : nil, probes: editor ? nil : (still, moving))
    sleepMs(1000)
    for run in 0..<runs {
        DispatchQueue.main.sync {
            window.level = NSWindow.Level(rawValue: 25)
            window.orderFrontRegardless()
        }
        sleepMs(150)
        checkCoverage()
        let before = largeWindows(toolPids(bundles))
        if editor {
            try editorRun(run, bundles, keys, window, log, tool)
            continue
        }
        let first = log.count
        let reference = log.since(max(0, first - 8)).prefix(8)
        guard let last = reference.last, reference.contains(where: { abs($0.moving - last.moving) > 1 }) else {
            fail("moving probe is stationary before the shortcut")
        }
        let still0 = reference.map(\.still).reduce(0, +) / Double(reference.count)
        let pressed = try startCapture(keys)
        sleepMs(700)
        let frames = log.since(first).filter { ms(pressed, $0.time) < 650 }
        let late = frames.filter { ms(pressed, $0.time) > 15 }
        let appear = late.first { abs($0.still - still0) > 3 }.map { ms(pressed, $0.time) }
        // The last frame whose moving square differs from the one before it: from there on the
        // square no longer changes. A live square changes every frame, so a final value reached
        // well before the end means a frozen copy covers it.
        // A fast panel can leave only one changed frame after 15 ms. Compare each displayed
        // frame with its actual predecessor, including the last one before the shortcut.
        var previous = last.moving
        var lastChange: Double?
        for frame in frames {
            if frame.time >= pressed && abs(frame.moving - previous) > 1 {
                lastChange = ms(pressed, frame.time)
            }
            previous = frame.moving
        }
        let frozen = lastChange.flatMap { $0 < 500 ? $0 : nil }
        // An empty window list after Escape also happens when the shortcut never showed a panel.
        let sawCapture = frozen != nil || !largeWindows(toolPids(bundles)).subtracting(before).isEmpty
        press("esc")
        var closed = sawCapture ? "escape" : "not-observed"
        for attempt in 0..<30 {
            sleepMs(100)
            if largeWindows(toolPids(bundles)).subtracting(before).isEmpty { break }
            if attempt == 5 || attempt == 15 { press("esc"); closed = "escape-again" }
            if attempt == 29 { fail("capture window still open") }
        }
        let fmt = { (v: Double?) in v.map { String(format: "%.1f", $0) } ?? "null" }
        emit("{\"run\":\(run),\"appear\":\(fmt(appear)),\"frozen\":\(fmt(frozen)),\"frames\":\(frames.count),\"closed\":\"\(closed)\"}")
        sleepMs(gap)
    }
    try await stream.stopCapture()
}

let command = argv.first ?? ""
let bundles = (opt("app") ?? "").split(separator: ",").map(String.init)
Task {
    switch command {
    case "pointer":
        guard let p = CGEvent(source: nil)?.location else { fail("no pointer") }
        emit("{\"x\":\(p.x),\"y\":\(p.y)}")
    case "restore-pointer":
        guard let x = opt("x").flatMap(Double.init), let y = opt("y").flatMap(Double.init) else { fail("missing pointer position") }
        CGWarpMouseCursorPosition(CGPoint(x: x, y: y))
        emit("{\"restored\":true}")
    case "check":
        emit("{\"accessibility\":\(AXIsProcessTrusted()),\"screen_recording\":\(CGPreflightScreenCaptureAccess())}")
    case "occupied":
        let pids = toolPids(bundles)
        let visible = visibleWindows().contains { pids.contains($0.pid) && $0.bounds.width > 80 && $0.bounds.height > 50 }
        let hidden = NSWorkspace.shared.runningApplications.contains { app in
            bundles.contains(app.bundleURL?.path ?? "") && app.isHidden
        }
        emit("{\"visible\":\(visible),\"hidden\":\(hidden)}")
    case "perm": perm()
    case "mem": mem(bundles)
    case "input": input()
    case "clip": clip()
    case "pattern", "editor":
        // Off the main thread: the main run loop must keep running so the test pattern's window
        // stays live while this sleeps between steps.
        Task.detached {
            do { try await patternRuns(bundles, editor: command == "editor") } catch { fail("\(error)") }
            exit(0)
        }
        return
    case "press":
        do { try await pressRuns(bundles) } catch { fail("\(error)") }
    default: fail("usage: perm | mem --app ... | press --app ... --keys ...")
    }
    exit(0)
}
RunLoop.main.run()
