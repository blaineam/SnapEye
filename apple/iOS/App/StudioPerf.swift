import Foundation
import UIKit
import os
import SnapEyeKit

/// A light meter of what the Studio costs the main thread, written to the app's diary (`ReaderTrace`, which CI and Hank read from
/// the UI-test mirror file) and to the unified log (subsystem `com.blainemiller.snapeye`, category `studio-perf`) as one line
/// every five seconds while the Studio is open: how late the main thread answered a 50 ms timer (a stall is time it was not
/// free for a tap, a scroll or a frame), how long the picture pump's read and its main-thread drawing took, and the heat.
/// design/STUDIO-HEAT.md, "Reading it on a phone".
@MainActor
final class StudioPerf {
    static let shared = StudioPerf()
    private let log = Logger(subsystem: "com.blainemiller.snapeye", category: "studio-perf")
    private var timer: Timer?
    private var last = Date(), windowStart = Date()
    private var stallMax = 0.0, stalls100 = 0, ticks = 0, turns = 0
    private var readMax = 0.0, drawMax = 0.0

    func start() {
        guard timer == nil else { return }
        last = Date(); windowStart = last
        let t = Timer(timeInterval: 0.05, repeats: true) { [weak self] _ in MainActor.assumeIsolated { self?.beat() } }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }
    func stop() { timer?.invalidate(); timer = nil }

    func turn(read: Double, mainWork: Double) { turns += 1; readMax = max(readMax, read); drawMax = max(drawMax, mainWork) }

    /// The process's CPU time so far (user + system, every thread), for CPU % between two lines (`-SNAPEYE_DIAG` reading only).
    static func cpuSeconds() -> Double {
        var info = task_thread_times_info()
        var n = mach_msg_type_number_t(MemoryLayout<task_thread_times_info>.size / MemoryLayout<natural_t>.size)
        let kr = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(n)) { task_info(mach_task_self_, task_flavor_t(TASK_THREAD_TIMES_INFO), $0, &n) } }
        guard kr == KERN_SUCCESS else { return -1 }
        var basic = mach_task_basic_info()
        var m = mach_msg_type_number_t(MemoryLayout<mach_task_basic_info>.size / MemoryLayout<natural_t>.size)
        let kb = withUnsafeMutablePointer(to: &basic) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(m)) { task_info(mach_task_self_, task_flavor_t(MACH_TASK_BASIC_INFO), $0, &m) } }
        let live = Double(info.user_time.seconds) + Double(info.user_time.microseconds) / 1e6 + Double(info.system_time.seconds) + Double(info.system_time.microseconds) / 1e6
        guard kb == KERN_SUCCESS else { return live }
        let done = Double(basic.user_time.seconds) + Double(basic.user_time.microseconds) / 1e6 + Double(basic.system_time.seconds) + Double(basic.system_time.microseconds) / 1e6
        return live + done
    }

    private func beat() {
        let now = Date()
        let late = max(0, now.timeIntervalSince(last) * 1000 - 50)
        last = now; ticks += 1
        stallMax = max(stallMax, late)
        if late > 100 { stalls100 += 1 }
        // `-SNAPEYE_DIAG` runs are measurements, never to be left cooking a phone: at "serious" or worse the app writes
        // the reason and quits, whoever started the run and whatever is on screen.
        if ReaderTrace.diag, ProcessInfo.processInfo.thermalState.rawValue >= ProcessInfo.ThermalState.serious.rawValue {
            let stop = "DIAG stop: the device reached thermal state \(ProcessInfo.processInfo.thermalState.rawValue) (serious or worse); the measurement ends here"
            ReaderTrace.note(stop); log.notice("\(stop, privacy: .public)")
            exit(0)
        }
        guard now.timeIntervalSince(windowStart) >= 5 else { return }
        let line = String(format: "studio perf 5s: main stall max %.0f ms (%d over 100 ms), pump %d turns, read max %.0f ms, main draw max %.1f ms, thermal %d, cpu %.1f s",
                          stallMax, stalls100, turns, readMax, drawMax, ProcessInfo.processInfo.thermalState.rawValue, Self.cpuSeconds())
        ReaderTrace.note(line); log.notice("\(line, privacy: .public)")
        // Beside the engine's own `frames 5s:` line: what the cameras gave and what the encoders made the writers wait.
        for (name, tally) in [("cameras 5s", FrameTally.cameras), ("encoder waits 5s", FrameTally.encoders)] {
            if let said = tally.take() { ReaderTrace.note("\(name): \(said)"); log.notice("\(name, privacy: .public): \(said, privacy: .public)") }
        }
        // UI tests only: what keeps XCUITest from finding the app idle ("App animations complete notification not received") is a
        // layer that is still animating; the diary names them, so a hang after a rotation says which view it was.
        if StudioController.uiTest, let pending = Self.animatingLayers() { ReaderTrace.note(pending); log.notice("\(pending, privacy: .public)") }
        windowStart = now; stallMax = 0; stalls100 = 0; turns = 0; readMax = 0; drawMax = 0
    }

    /// The layers in every window that carry an animation right now, as one diary line (nil when none does): how many, and the
    /// first few as `LayerClass:key` with `∞` for one that repeats forever (that one never lets the app go idle). Test builds' diary only.
    static func animatingLayers(limit: Int = 6, nodeCap: Int = 6000) -> String? {
        var roots: [CALayer] = []
        for scene in UIApplication.shared.connectedScenes { roots += ((scene as? UIWindowScene)?.windows ?? []).map(\.layer) }
        return animatingLayers(in: roots, limit: limit, nodeCap: nodeCap)
    }

    static func animatingLayers(in roots: [CALayer], limit: Int = 6, nodeCap: Int = 6000) -> String? {
        var count = 0, forever = 0, seen = 0
        var names: [String] = []
        func walk(_ l: CALayer) {
            guard seen < nodeCap else { return }
            seen += 1
            for key in l.animationKeys() ?? [] {
                count += 1
                let inf = (l.animation(forKey: key)?.repeatCount ?? 0) == .infinity || (l.animation(forKey: key)?.repeatDuration ?? 0) == .infinity
                if inf { forever += 1 }
                if names.count < limit { names.append("\(type(of: l)):\(key)\(inf ? "∞" : "")") }
            }
            for c in l.sublayers ?? [] { walk(c) }
        }
        for r in roots { walk(r) }
        guard count > 0 else { return nil }
        return "animations pending: \(count) (\(forever) repeating forever) in \(seen) layers: " + names.joined(separator: ", ")
    }
}
