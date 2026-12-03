import Foundation
import Carbon.HIToolbox

/// Global shortcuts through Carbon's RegisterEventHotKey: no Accessibility or Input Monitoring
/// permission, and allowed in the App Sandbox.
public final class HotKeyCenter {
    public enum Failure: Error, Equatable { case unknownKey(String), taken(String) }
    private var refs: [UInt32: EventHotKeyRef] = [:]
    private var handlers: [UInt32: () -> Void] = [:]
    private var next: UInt32 = 1
    private var eventHandler: EventHandlerRef?

    public init() {
        var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
        InstallEventHandler(GetApplicationEventTarget(), { _, event, user in
            var id = EventHotKeyID()
            GetEventParameter(event, EventParamName(kEventParamDirectObject), EventParamType(typeEventHotKeyID), nil,
                              MemoryLayout<EventHotKeyID>.size, nil, &id)
            let me = Unmanaged<HotKeyCenter>.fromOpaque(user!).takeUnretainedValue()
            me.handlers[id.id]?()
            return noErr
        }, 1, &spec, Unmanaged.passUnretained(self).toOpaque(), &eventHandler)
    }

    deinit { unregisterAll(); if let h = eventHandler { RemoveEventHandler(h) } }

    @discardableResult
    public func register(_ hk: Hotkey, _ action: @escaping () -> Void) throws -> UInt32 {
        guard let code = KeyCodes.keyCode(hk) else { throw Failure.unknownKey(hk.description) }
        let id = next; next += 1
        var ref: EventHotKeyRef?
        let st = RegisterEventHotKey(code, KeyCodes.modifiers(hk), EventHotKeyID(signature: OSType(0x534E4559), id: id),
                                     GetApplicationEventTarget(), 0, &ref)
        guard st == noErr, let r = ref else { throw Failure.taken(hk.description) }
        refs[id] = r; handlers[id] = action
        return id
    }

    public func unregisterAll() { refs.values.forEach { UnregisterEventHotKey($0) }; refs = [:]; handlers = [:] }

    /// Test hook: what a key press does, without synthesising HID events.
    func fire(_ id: UInt32) { handlers[id]?() }
}
