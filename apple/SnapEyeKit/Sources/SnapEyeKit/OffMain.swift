import Foundation

/// Where the Studio asks the system things that can make it wait: which cameras and sound devices exist, whether the speech
/// recogniser can work on this device. Such a question goes to a system service, and a service that is slow to start keeps
/// the caller waiting for as long as it takes (seconds on a busy machine; minutes were seen on a CI simulator). Asked on the
/// main thread, that wait is a Studio that does not draw and does not answer a tap. So the question is asked on a queue of
/// its own and the answer is handed to the main thread when it arrives; the Studio shows its picture and controls at once
/// and fills in what was found.
///
/// A lane made with `inOrder` (the default) asks one question at a time, so answers arrive in the order the questions were
/// asked (a device list read later never lands before one read earlier). `OffMain.shared` runs its work side by side, for
/// questions that have nothing to do with each other: one that hangs does not hold up the next.
public final class OffMain: Sendable {
    private let queue: DispatchQueue

    public init(_ label: String, inOrder: Bool = true) {
        queue = DispatchQueue(label: "snapeye.offmain." + label, qos: .userInitiated, attributes: inOrder ? [] : .concurrent)
    }

    public static let shared = OffMain("shared", inOrder: false)

    /// Does `work` off the main thread and gives `then` its answer on the main thread. The work is queued before this
    /// returns, so two calls on one in-order lane are done, and answered, in the order they were made.
    public func read<T: Sendable>(_ work: @escaping @Sendable () -> T, then: @escaping @MainActor @Sendable (T) -> Void) {
        queue.async {
            let answer = work()
            DispatchQueue.main.async { MainActor.assumeIsolated { then(answer) } }
        }
    }

    /// Does `work` off the main thread and returns its answer to whoever awaits it. The caller's thread is free meanwhile.
    public func run<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
        await withCheckedContinuation { c in queue.async { c.resume(returning: work()) } }
    }
}
