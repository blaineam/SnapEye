import AppKit

/// Turns a Mac key press into the chord the engine's key map speaks ("Ctrl+P", "Space", "F5", "Ctrl+Shift+3"; spelled as
/// studio-core's `keys::normalise` does: modifiers in the order Ctrl, Alt, Shift, Meta, then the key).
struct KeyChord {
    var characters: String           // charactersIgnoringModifiers
    var keyCode: UInt16
    var control: Bool, option: Bool, shift: Bool, command: Bool

    init(characters: String, keyCode: UInt16, control: Bool = false, option: Bool = false, shift: Bool = false, command: Bool = false) {
        self.characters = characters; self.keyCode = keyCode; self.control = control; self.option = option; self.shift = shift; self.command = command
    }
    init(_ e: NSEvent) {
        self.init(characters: e.charactersIgnoringModifiers ?? "", keyCode: e.keyCode,
                  control: e.modifierFlags.contains(.control), option: e.modifierFlags.contains(.option),
                  shift: e.modifierFlags.contains(.shift), command: e.modifierFlags.contains(.command))
    }

    /// The key's name, or nil for a key the map cannot name.
    var keyName: String? {
        switch keyCode {
        case 49: return "Space"
        case 36, 76: return "Enter"
        case 53: return "Escape"
        case 51: return "Backspace"
        case 48: return "Tab"
        case 123: return "Left"
        case 124: return "Right"
        case 125: return "Down"
        case 126: return "Up"
        case 122: return "F1"; case 120: return "F2"; case 99: return "F3"; case 118: return "F4"
        case 96: return "F5"; case 97: return "F6"; case 98: return "F7"; case 100: return "F8"
        case 101: return "F9"; case 109: return "F10"; case 103: return "F11"; case 111: return "F12"
        default: break
        }
        guard let c = characters.first, characters.count == 1, !c.isNewline else { return nil }
        return String(c).uppercased()
    }

    var chord: String? {
        guard let key = keyName else { return nil }
        return [control ? "Ctrl" : nil, option ? "Alt" : nil, shift ? "Shift" : nil, command ? "Meta" : nil, key].compactMap { $0 }.joined(separator: "+")
    }
}
