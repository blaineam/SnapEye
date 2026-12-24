import Foundation
import os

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

    private func beat() {
        let now = Date()
        let late = max(0, now.timeIntervalSince(last) * 1000 - 50)
        last = now; ticks += 1
        stallMax = max(stallMax, late)
        if late > 100 { stalls100 += 1 }
        guard now.timeIntervalSince(windowStart) >= 5 else { return }
        let line = String(format: "studio perf 5s: main stall max %.0f ms (%d over 100 ms), pump %d turns, read max %.0f ms, main draw max %.1f ms, thermal %d",
                          stallMax, stalls100, turns, readMax, drawMax, ProcessInfo.processInfo.thermalState.rawValue)
        ReaderTrace.note(line); log.notice("\(line, privacy: .public)")
        windowStart = now; stallMax = 0; stalls100 = 0; turns = 0; readMax = 0; drawMax = 0
    }
}
