import Foundation

/// What the "Delete this scene?" question says besides the scene's name: what is put on air in its place, and what goes with it.
public enum StudioSceneRemoval {
    /// The titles and overlays that belong to this scene alone (not those shown on every stage): the engine removes them with it.
    public static func ownedTitles(of scene: String, in s: StudioState) -> [StudioTitleRow] {
        StudioTitleRow.allRows(s).filter { $0.scene == scene }
    }

    /// The lines under the scene's name, one to a line, empty when there is nothing to add.
    public static func note(for sc: StudioItem, in s: StudioState) -> String {
        var lines: [String] = []
        if sc.program { lines.append(tr("It is on air. Studio puts another scene on air first.")) }
        else if sc.preview { lines.append(tr("It is picked next. Studio picks another scene first.")) }
        if !ownedTitles(of: sc.itemID, in: s).isEmpty { lines.append(tr("Its own titles and overlays are deleted with it.")) }
        return lines.joined(separator: "\n")
    }
}
