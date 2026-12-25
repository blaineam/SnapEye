import XCTest
import CoreGraphics
@testable import SnapEyeKit

/// The phone's panel and landscape geometry (design/STUDIO-PHONE-PANELS.md 2, 4 and 7): pure functions, every phone size.
final class StudioPhonePanelTests: XCTestCase {
    /// An upright phone's column as the spec models it: top bar 44, the two pictures sharing what is left, strip 100, controls
    /// 96, rail 60, five 8 pt gaps; the Studio's height is the screen less the status bar, 40 pt of margin (once the Studio/Slides row, now gone: the model keeps the room) and the tab bar.
    struct Column {
        var width: CGFloat, topBar: CGRect, program: CGRect, strip: CGRect, controls: CGRect, rail: CGRect
        init(screen: CGSize, statusBar: CGFloat, tabBar: CGFloat) {
            let h = screen.height - statusBar - 40 - tabBar
            width = screen.width
            let colW = screen.width - 16
            topBar = CGRect(x: 8, y: 0, width: colW, height: 44)
            let share = (h - 44 - 100 - 96 - 60 - 5 * 8 - 8) / 2
            let ph = min(share, colW * 9 / 16), pw = ph * 16 / 9
            program = CGRect(x: (screen.width - pw) / 2, y: topBar.maxY + 8, width: pw, height: ph)
            let next = CGRect(x: program.minX, y: program.maxY + 8, width: pw, height: ph)
            strip = CGRect(x: 8, y: max(next.maxY, program.maxY + 8 + share) + 8, width: colW, height: 100)
            controls = CGRect(x: 8, y: strip.maxY + 8, width: colW, height: 96)
            rail = CGRect(x: 8, y: controls.maxY + 8, width: colW, height: 60)
        }
    }
    static let phones: [(String, Column)] = [
        ("375x667", Column(screen: CGSize(width: 375, height: 667), statusBar: 20, tabBar: 49)),
        ("390x844", Column(screen: CGSize(width: 390, height: 844), statusBar: 47, tabBar: 83)),
        ("402x874", Column(screen: CGSize(width: 402, height: 874), statusBar: 62, tabBar: 83)),
        ("440x956", Column(screen: CGSize(width: 440, height: 956), statusBar: 62, tabBar: 83)),
    ]

    func testTheSmallestAndLargestPhonesMatchTheSpecsPictureSizes() {
        let small = Self.phones[0].1.program, large = Self.phones[3].1.program
        XCTAssertEqual(small.width, 187, accuracy: 1); XCTAssertEqual(small.height, 105, accuracy: 1)
        XCTAssertEqual(large.width, 376, accuracy: 1); XCTAssertEqual(large.height, 212, accuracy: 1)
    }

    func testAtRestThePanelIsUnderTheProgramAndNeverOverTheControlsOrTheRail() {
        for (name, c) in Self.phones {
            let room = StudioStage.phonePanelRestRoom(program: c.program, controlsTop: c.controls.minY)
            XCTAssertGreaterThan(room, 200, "\(name): a usable rest room")
            for content in [CGFloat(80), room - StudioStage.phonePanelHeader, 2000] {
                let f = StudioStage.phonePanel(width: c.width, program: c.program, controlsTop: c.controls.minY, topBarBottom: c.topBar.maxY,
                                               contentHeight: content, expanded: false)
                XCTAssertFalse(f.intersects(c.program), "\(name) content \(content): never over the program picture")
                XCTAssertFalse(f.intersects(c.controls), "\(name) content \(content): never over the controls")
                XCTAssertFalse(f.intersects(c.rail), "\(name) content \(content): never over the rail")
                XCTAssertEqual(f.minY, c.program.maxY + 8, accuracy: 0.01, "\(name): 8 pt under the program picture")
                XCTAssertEqual(f.minX, 8); XCTAssertEqual(f.maxX, c.width - 8, "\(name): the column's width")
                let fits = StudioStage.phonePanelHeader + content <= room
                XCTAssertEqual(f.height, fits ? StudioStage.phonePanelHeader + content : room, accuracy: 0.01,
                               "\(name) content \(content): header plus content when that fits, the rest room when not")
                XCTAssertEqual(StudioStage.phonePanelCanExpand(program: c.program, controlsTop: c.controls.minY, contentHeight: content), !fits,
                               "\(name) content \(content): the taller height is offered only to content taller than the rest room")
            }
        }
    }

    func testAShortSlidesPanelLeavesTheStripInViewOnLargerPhones() {
        // The Slides panel's content (about 144 with its padding) on the 402 x 874 and larger phones: the panel ends above the strip's end.
        for (name, c) in Self.phones.dropFirst(2) {
            let f = StudioStage.phonePanel(width: c.width, program: c.program, controlsTop: c.controls.minY, topBarBottom: c.topBar.maxY,
                                           contentHeight: 144, expanded: false)
            XCTAssertLessThan(f.maxY, c.strip.maxY, "\(name): part of the strip stays in view under a short panel")
        }
    }

    func testExpandedRunsFromUnderTheTopBarToAboveTheControls() {
        for (name, c) in Self.phones {
            let f = StudioStage.phonePanel(width: c.width, program: c.program, controlsTop: c.controls.minY, topBarBottom: c.topBar.maxY,
                                           contentHeight: 2000, expanded: true)
            XCTAssertEqual(f.minY, c.topBar.maxY + 8, "\(name): 8 under the top bar")
            XCTAssertEqual(f.maxY, c.controls.minY - 8, "\(name): 8 above the controls")
            XCTAssertFalse(f.intersects(c.topBar)); XCTAssertFalse(f.intersects(c.controls)); XCTAssertFalse(f.intersects(c.rail))
        }
    }

    func testWithTheKeyboardUpThePanelEndsAboveIt() {
        for (name, c) in Self.phones {
            for keyboard in [c.controls.minY - 20, c.program.maxY + 200, c.program.maxY + 100] {
                let f = StudioStage.phonePanel(width: c.width, program: c.program, controlsTop: c.controls.minY, topBarBottom: c.topBar.maxY,
                                               keyboardTop: keyboard, contentHeight: 2000, expanded: false)
                XCTAssertEqual(f.maxY, keyboard - 8, accuracy: 0.01, "\(name): 8 above the keyboard")
                if keyboard - 8 - (c.program.maxY + 8) < StudioStage.phoneKeyboardMinimum {
                    XCTAssertEqual(f.minY, c.topBar.maxY + 8, "\(name): too little room under the program, so the expanded top edge")
                } else {
                    XCTAssertEqual(f.minY, c.program.maxY + 8, "\(name): still under the program")
                }
            }
        }
    }

    // MARK: landscape

    static let landscapeContents: [(String, CGSize)] = [("667x375", CGSize(width: 651, height: 359)), ("874x402", CGSize(width: 734, height: 365)),
                                                        ("956x440", CGSize(width: 816, height: 403))]

    func testLandscapeNothingOverlapsAndEverythingIsInside() {
        for (name, content) in Self.landscapeContents {
            let bounds = CGRect(origin: .zero, size: content)
            for open in [false, true] {
                for rows in [1, 2] {
                    let f = StudioStage.landscape(content: content, panelOpen: open, controlsRows: rows)
                    var parts = [("picture", f.picture), ("controls", f.controls), ("strip", f.strip), ("rail", f.rail)]
                    if open { parts.append(("panel", f.panel)) }
                    for (a, ra) in parts {
                        XCTAssertTrue(bounds.contains(ra), "\(name) open \(open) rows \(rows): \(a) \(ra) inside the content")
                        for (b, rb) in parts where a < b {
                            XCTAssertFalse(ra.intersects(rb), "\(name) open \(open) rows \(rows): \(a) and \(b) do not overlap")
                        }
                    }
                    XCTAssertEqual(f.rail.height, 292, "\(name): the rail fits whole (six rows)")
                    XCTAssertEqual(f.picture.width / max(f.picture.height, 1), 16.0 / 9.0, accuracy: 0.02, "\(name): a 16:9 picture")
                    if open { XCTAssertTrue((248...340).contains(f.panel.width), "\(name): the panel is 248 to 340 wide") }
                    XCTAssertGreaterThanOrEqual(f.controls.width, 180, "\(name) open \(open) rows \(rows): room for Record's symbol and Go Live")
                }
            }
        }
    }

    func testLandscapeMatchesTheSpecsTable() {
        let want: [(CGSize, CGSize, CGFloat, CGSize)] = [
            // content, picture with no panel, panel width, picture with a panel
            (CGSize(width: 651, height: 359), CGSize(width: 347, height: 195), 248, CGSize(width: 283, height: 159)),
            (CGSize(width: 734, height: 365), CGSize(width: 357, height: 201), 257, CGSize(width: 357, height: 201)),
            (CGSize(width: 816, height: 403), CGSize(width: 425, height: 239), 271, CGSize(width: 425, height: 239)),
        ]
        for (content, closed, panelW, opened) in want {
            let a = StudioStage.landscape(content: content, panelOpen: false, controlsRows: 1)
            let b = StudioStage.landscape(content: content, panelOpen: true, controlsRows: 1)
            XCTAssertEqual(a.picture.size, closed, "\(content): the picture with no panel")
            XCTAssertEqual(b.panel.width, panelW, "\(content): the panel's width")
            XCTAssertEqual(b.panel.height, content.height, "\(content): the panel's height")
            XCTAssertEqual(b.picture.size, opened, "\(content): the picture with a panel")
            XCTAssertEqual(a.rail.size, CGSize(width: 104, height: 292))
            if content.width > 651 { XCTAssertEqual(a.picture, b.picture, "\(content): opening a panel resizes nothing") }
        }
    }

    func testCutAndTakeTakeASecondRowOnlyOnTheSmallestPhoneWithAPanel() {
        for (name, content) in Self.landscapeContents {
            for open in [false, true] {
                let rows = StudioStage.landscapeControlsRows(content: content, panelOpen: open, previewMode: true)
                XCTAssertEqual(rows, name == "667x375" && open ? 2 : 1, "\(name) panel \(open)")
                XCTAssertEqual(StudioStage.landscapeControlsRows(content: content, panelOpen: open, previewMode: false), 1, "\(name): without Preview first, one row")
            }
        }
    }

    /// The Output chip says the size and rate whole, so a bar too narrow for Record's symbol, Go Live and the chip (with Cut and Take
    /// while Preview first is on) puts the chip on a second row rather than cutting it to "Ou…" or running past the bar's edge.
    func testTheOutputChipIsNeverCutOrPushedPastTheBar() {
        for (name, content) in Self.landscapeContents {
            for open in [false, true] {
                for preview in [false, true] {
                    let rows = StudioStage.landscapeControlsRows(content: content, panelOpen: open, previewMode: preview, chip: true)
                    let width = StudioStage.landscape(content: content, panelOpen: open, controlsRows: 1).controls.width
                    let need = preview ? StudioStage.landscapeOneRowWidthWithChipAndTake : StudioStage.landscapeOneRowWidthWithChip
                    XCTAssertEqual(rows, width < need ? 2 : 1, "\(name) panel \(open) preview \(preview): bar \(width)")
                    if name == "667x375" && open { XCTAssertEqual(rows, 2, "the smallest phone with a panel needs the chip's own row") }
                    if !open { XCTAssertEqual(rows, 1, "\(name): with no panel one row holds Record, Go Live, the chip, Cut and Take") }
                }
            }
        }
    }

    func testLandscapeNextPictureIsBesideTheProgramAtMostHalfItsWidth() {
        for (name, content) in Self.landscapeContents {
            let f = StudioStage.landscape(content: content, panelOpen: false, controlsRows: 1)
            XCTAssertFalse(f.next.intersects(f.picture), name)
            XCTAssertLessThanOrEqual(f.next.width, f.picture.width / 2 + 0.5, name)
            XCTAssertLessThanOrEqual(f.next.maxX, f.rail.minX - 8 + 0.5, "\(name): left of the rail")
            XCTAssertGreaterThan(f.next.width, 100, "\(name): big enough to see")
        }
    }

    /// A panel whose content needs more than 248 (a title's Edit, Show and "..." row) gets that width, never more than 340, and
    /// the picture gives way rather than lie under it.
    func testLandscapeAWiderPanelTakesItsWidthFromThePicture() {
        for (name, content) in Self.landscapeContents {
            for least: CGFloat in [283, 400] {
                let f = StudioStage.landscape(content: content, panelOpen: true, controlsRows: 1, panelMinWidth: least)
                XCTAssertGreaterThanOrEqual(f.panel.width, min(least, 340) - 0.5, "\(name) \(least): the panel is wide enough")
                XCTAssertLessThanOrEqual(f.panel.width, 340.5, "\(name) \(least): and no wider than 340")
                XCTAssertLessThanOrEqual(f.picture.maxX + 8, f.panel.minX + 0.5, "\(name) \(least): the picture is beside it")
                XCTAssertLessThanOrEqual(f.panel.maxX + 8, f.rail.minX + 0.5, "\(name) \(least): left of the rail")
                XCTAssertEqual(f.picture.width / f.picture.height, 16.0 / 9.0, accuracy: 0.05, "\(name) \(least): still 16:9")
            }
        }
    }
}
