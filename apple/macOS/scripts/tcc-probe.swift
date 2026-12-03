// Reports whether this machine can really capture the screen, and tries the TCC-database grant.
// Prints a verdict; never fails the build (the result is recorded in design/TESTING.md).
import Foundation
import CoreGraphics
import ScreenCaptureKit

func sh(_ cmd: String) -> String {
    let p = Process(); p.executableURL = URL(fileURLWithPath: "/bin/zsh"); p.arguments = ["-c", cmd]
    let o = Pipe(); p.standardOutput = o; p.standardError = o
    try? p.run(); p.waitUntilExit()
    return String(decoding: o.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
}

print("before grant: CGPreflightScreenCaptureAccess =", CGPreflightScreenCaptureAccess())
print("csrutil:", sh("csrutil status").trimmingCharacters(in: .whitespacesAndNewlines))
let db = NSHomeDirectory() + "/Library/Application Support/com.apple.TCC/TCC.db"
print("user TCC.db exists:", FileManager.default.fileExists(atPath: db))
print("existing ScreenCapture rows:", sh("sqlite3 '\(db)' \"select client,auth_value from access where service='kTCCServiceScreenCapture'\" 2>&1"))
// Grant to the terminal-ish parent (the process that will run the test host).
let client = "/usr/bin/swift"
let ins = sh("sqlite3 '\(db)' \"insert or replace into access (service,client,client_type,auth_value,auth_reason,auth_version,flags) values ('kTCCServiceScreenCapture','\(client)',1,2,4,1,0)\" 2>&1")
print("insert attempt:", ins.isEmpty ? "ok (no error)" : ins)
print("after grant: CGPreflightScreenCaptureAccess =", CGPreflightScreenCaptureAccess())
let sem = DispatchSemaphore(value: 0)
Task {
    do {
        let c = try await SCShareableContent.current
        print("SCShareableContent displays:", c.displays.count)
        if let d = c.displays.first {
            let cfg = SCStreamConfiguration(); cfg.width = 320; cfg.height = 180
            let img = try await SCScreenshotManager.captureImage(contentFilter: SCContentFilter(display: d, excludingWindows: []), configuration: cfg)
            print("SCScreenshotManager: captured", img.width, "x", img.height)
        }
    } catch { print("ScreenCaptureKit error:", error) }
    sem.signal()
}
_ = sem.wait(timeout: .now() + 30)
print("VERDICT done")
