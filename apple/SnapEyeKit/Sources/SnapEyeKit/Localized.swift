import Foundation

// Text that is built at run time (a status word from the engine, a label chosen in a ternary, a dictionary
// lookup) cannot be picked up by Xcode's string extraction. `tr` looks the English text up in the shared
// catalog (apple/Localization/Localizable.xcstrings) at run time; `trf` does the same for a format with
// %@ / %lld placeholders. The catalog lives in the app bundle, so these use the main bundle.

/// The person's-language text for an English key, or the key itself when the catalog has no entry.
public func tr(_ key: String) -> String {
    String(localized: String.LocalizationValue(key))
}

/// `tr` for a format string, filled with `args`.
public func trf(_ key: String, _ args: CVarArg...) -> String {
    String(format: tr(key), locale: Locale.current, arguments: args)
}
