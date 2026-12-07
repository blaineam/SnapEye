import Foundation
import Security
import SnapEyeKit

/// The remote's device secret is a credential: Keychain, this device only (so it is not in a backup), never UserDefaults.
/// A pairing from before the secure remote does not decode and is forgotten.
enum PairingStore {
    private static let service = "com.blainemiller.snapeye.pairing"
    static func save(_ p: RemotePairing) {
        guard let data = try? JSONEncoder().encode(p) else { return }
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service]
        SecItemDelete(q as CFDictionary)
        var add = q
        add[kSecValueData as String] = data
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        SecItemAdd(add as CFDictionary, nil)
    }
    static func load() -> RemotePairing? {
        let q: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service,
                                kSecReturnData as String: true, kSecMatchLimit as String: kSecMatchLimitOne]
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
        guard let p = try? JSONDecoder().decode(RemotePairing.self, from: d) else { clear(); return nil }
        return p
    }
    static func clear() {
        SecItemDelete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service] as CFDictionary)
    }
}
