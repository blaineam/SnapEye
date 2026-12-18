import XCTest
import UIKit
import SnapEyeKit

/// The button that owns a "…" menu on iPhone and iPad (`StudioStableMenu`). The lists it sits in are redrawn several times a
/// second; each redraw hands it the items again. It must keep the menu it has (an open menu that is replaced does not come to
/// rest) and still do what the newest items say.
@MainActor
final class StudioMenuButtonTests: XCTestCase {
    private func actions(_ button: StudioMenuButton) -> [UIAction] { (button.menu?.children ?? []).compactMap { $0 as? UIAction } }

    func testTheMenuIsKeptWhileItLooksTheSameAndDoesWhatTheNewestItemsSay() throws {
        var pressed: [String] = []
        let button = StudioMenuButton(frame: CGRect(x: 0, y: 0, width: 44, height: 44))
        button.set(label: "More for Lower third", id: "studio-title-more-a", items: [
            StudioMenuItem("Duplicate") { pressed.append("duplicate 1") },
            StudioMenuItem("Delete…", destructive: true) { pressed.append("delete 1") },
        ])
        XCTAssertTrue(button.showsMenuAsPrimaryAction, "a tap opens the menu")
        XCTAssertEqual(button.accessibilityLabel, "More for Lower third")
        XCTAssertEqual(button.accessibilityIdentifier, "studio-title-more-a")
        XCTAssertTrue(button.isAccessibilityElement)
        let first = try XCTUnwrap(button.menu)
        XCTAssertEqual(actions(button).map(\.title), [tr("Duplicate"), tr("Delete…")])
        XCTAssertFalse(actions(button)[0].attributes.contains(.destructive))
        XCTAssertTrue(actions(button)[1].attributes.contains(.destructive))
        XCTAssertEqual(button.builds, 1)

        // Forty redraws of the list with items that look the same: the very same menu, not a new one.
        for turn in 2...41 {
            button.set(label: "More for Lower third", id: "studio-title-more-a", items: [
                StudioMenuItem("Duplicate") { pressed.append("duplicate \(turn)") },
                StudioMenuItem("Delete…", destructive: true) { pressed.append("delete \(turn)") },
            ])
        }
        XCTAssertTrue(button.menu === first, "the menu was not replaced")
        XCTAssertEqual(button.builds, 1)
        // An item of that kept menu does what the newest redraw said.
        actions(button)[1].performWithSender(nil, target: nil)
        XCTAssertEqual(pressed, ["delete 41"])
    }

    func testTheMenuIsBuiltAgainWhenItLooksDifferent() throws {
        var pressed: [String] = []
        let button = StudioMenuButton(frame: .zero)
        button.set(label: "More for A", id: "studio-dest-more-a", items: [StudioMenuItem("Remove…", destructive: true, enabled: false) { pressed.append("remove") }])
        XCTAssertTrue(actions(button)[0].attributes.contains(.disabled), "a destination that cannot be removed")
        let first = try XCTUnwrap(button.menu)
        button.set(label: "More for A", id: "studio-dest-more-a", items: [StudioMenuItem("Remove…", destructive: true) { pressed.append("remove") }])
        XCTAssertFalse(button.menu === first)
        XCTAssertFalse(actions(button)[0].attributes.contains(.disabled))
        XCTAssertEqual(button.builds, 2)
        // A title that gains Duplicate, with a picture on an item.
        button.set(label: "More for B", id: "studio-scene-more-b", items: [
            StudioMenuItem("Edit scene", systemImage: "slider.horizontal.3") { pressed.append("edit") },
            StudioMenuItem("Delete scene…", systemImage: "trash", destructive: true) { pressed.append("delete") },
        ])
        XCTAssertEqual(button.builds, 3)
        XCTAssertEqual(button.accessibilityLabel, "More for B"); XCTAssertEqual(button.accessibilityIdentifier, "studio-scene-more-b")
        XCTAssertEqual(actions(button).map(\.title), [tr("Edit scene"), tr("Delete scene…")])
        XCTAssertNotNil(actions(button)[0].image)
        actions(button)[0].performWithSender(nil, target: nil)
        XCTAssertEqual(pressed, ["edit"])
    }
}
