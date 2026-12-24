import XCTest

/// Bringing a control of a phone's floating panel into reach the way a person does: expand the panel, then scroll it until the
/// control lies whole inside the panel's list. `isHittable` alone is not enough: an element whose last two points show above the
/// panel's bottom edge counts as hittable, and a tap there lands on the edge, not on the control (the Rundown examples, the
/// Scenes layouts). A swipe with momentum also runs past a control between two checks, so each drag is measured from where the
/// control is and ends with a hold, which stops the list.
enum PanelReach {
    /// The grabber's label while the panel can be made taller, in the two languages the UI tests run in.
    static let expandLabels: Set<String> = ["Expand panel", "Bereich vergrößern"]

    static func expand(_ app: XCUIApplication) {
        let grabber = app.buttons["studio-panel-grabber"]
        if grabber.exists, grabber.isHittable, expandLabels.contains(grabber.label) { grabber.tap(); Thread.sleep(forTimeInterval: 0.6) }
    }

    /// How far above the list's bottom edge a control must end to count as in reach. A switch 19 pt above the bottom of the iPad
    /// Rundown panel took the tap (nothing happened, no dispatch) while the same switch higher up always worked: the rounded
    /// bottom of a floating panel is not a place a person taps, so a control is brought up out of it.
    static let bottomClear: CGFloat = 40

    /// Whether `e` lies in `list` so that a tap on it lands on it: whole where it fits, else its middle in view.
    static func isInside(_ e: XCUIElement, _ list: XCUIElement) -> Bool {
        guard e.exists else { return false }
        return isInside(e.frame, list.frame)
    }

    /// The same from two frames already read (each read of an element is a query of the whole tree, which is slow on a busy Studio).
    static func isInside(_ ef: CGRect, _ lf: CGRect) -> Bool {
        guard !ef.isEmpty, !lf.isEmpty else { return false }
        if ef.height <= lf.height - 8 - bottomClear { return ef.minY >= lf.minY + 2 && ef.maxY <= lf.maxY - bottomClear }
        return ef.midY > lf.minY + 8 && ef.midY < lf.maxY - 8
    }

    /// What a swipe must not start on: the Effects picture's stage and its handles, and the Straighten dial. A handle is a 44 pt square
    /// centred on a corner or an edge of the picture, so it reaches 22 pt beyond the stage into the panel's side margin and the
    /// gaps around it; a swipe that starts there is a crop (the recording of the landscape Effects test showed the bottom edge
    /// following a swipe that began 2.8 pt inside the panel: "Keeps 100% wide, 10% high"), and one that starts on the dial turns the picture.
    static let keepClear: [(id: String, margin: CGFloat)] = [("studio-picture-stage", 26), ("studio-picture-straighten", 8)]

    static func hazards(_ app: XCUIApplication) -> [CGRect] {
        keepClear.compactMap { k in
            let e = app.descendants(matching: .any)[k.id]
            guard e.exists else { return nil }
            let f = e.frame
            return f.isEmpty ? nil : f.insetBy(dx: -k.margin, dy: -k.margin)
        }
    }

    /// Drag the list's content by `distance` points (positive reveals what is below), x as a fraction of the list's width. The drag
    /// is centred on the list's middle; when its start would fall in one of `hazards` it starts at the nearest free height instead
    /// (the lowest for a drag upward, the highest for one downward, so the drag has the most room) and ends where its length
    /// takes it, which may be above or below the list: only where a touch starts decides what takes it.
    static func scroll(_ list: XCUIElement, by distance: CGFloat, dx: CGFloat, avoiding hazards: [CGRect] = []) {
        let lf = list.frame
        let h = lf.height
        guard h > 0 else { return }
        let len = min(abs(distance), h * 0.6)
        let up = distance > 0
        let x = lf.minX + dx * lf.width
        func free(_ y: CGFloat) -> Bool { !hazards.contains { $0.minX <= x && x <= $0.maxX && $0.minY <= y && y <= $0.maxY } }
        var startY = lf.midY + (up ? len / 2 : -len / 2)
        if !free(startY) {
            var best: CGFloat?
            var y = lf.minY + 6
            while y <= lf.maxY - bottomClear {
                if free(y), best == nil || (up ? y > best! : y < best!) { best = y }
                y += 4
            }
            if let best { startY = best }
        }
        let endY = up ? max(4, startY - len) : min(lf.maxY + 40, startY + len)
        let from = list.coordinate(withNormalizedOffset: CGVector(dx: dx, dy: (startY - lf.minY) / h))
        let to = list.coordinate(withNormalizedOffset: CGVector(dx: dx, dy: (endY - lf.minY) / h))
        from.press(forDuration: 0.1, thenDragTo: to, withVelocity: .slow, thenHoldForDuration: 0.3)
    }

    /// `marker`: the identifier of something inside the panel's list (default: the element itself). `dx`: where across the list the
    /// drag starts (a stage that takes drags is avoided with 0.02, the panel's side margin).
    @discardableResult
    static func reach(_ app: XCUIApplication, _ e: XCUIElement, listWith marker: String? = nil, inPanel panelID: String? = nil, dx: CGFloat = 0.5, timeout: TimeInterval = 20) -> Bool {
        let id = marker ?? e.identifier
        let anchor = marker.map { app.descendants(matching: .any)[$0] } ?? e
        // A control in a lazy grid below the fold is not in the accessibility tree until it is scrolled near (the Scenes layouts on a
        // phone: the first version waited 20 s for it and failed). With the panel named, the panel's own list is scrolled to look for it.
        let panelList = panelID.map { app.descendants(matching: .any)["studio-panel-" + $0].scrollViews.firstMatch }
        guard anchor.waitForExistence(timeout: panelList == nil ? timeout : 3) || panelList?.waitForExistence(timeout: timeout) == true else { return false }
        expand(app)
        // The innermost scroll view holding the control: on a phone on its side the tools scroll in a list of their own inside the
        // panel, and a drag on the outer panel moves nothing (the first version of this loop spent 15 minutes on that).
        let holders = app.scrollViews.containing(.any, identifier: id)
        var list = holders.firstMatch
        var smallest = CGFloat.greatestFiniteMagnitude
        for i in 0..<holders.count {
            let h = holders.element(boundBy: i), f = h.frame
            if !f.isEmpty, f.height < smallest { smallest = f.height; list = h }
        }
        if !list.exists, let panelList, panelList.exists { list = panelList }
        guard list.exists else { return e.waitForExistence(timeout: 2) && e.isHittable }
        var stuck = 0, lastY = CGFloat.nan
        for i in 0..<24 {
            if e.exists {
                let ef = e.frame, lf = list.frame
                if isInside(ef, lf) { if e.isHittable { return true } }
                else {
                    // A scroll that moved nothing twice means the list cannot bring it any closer: say so now, not after 24 drags.
                    stuck = ef.minY == lastY ? stuck + 1 : 0
                    if stuck >= 2 { return false }
                    lastY = ef.minY
                    if ef.maxY > lf.maxY - bottomClear { scroll(list, by: max(40, ef.maxY - (lf.maxY - bottomClear - 12)), dx: dx, avoiding: hazards(app)) }
                    else { scroll(list, by: -max(40, (lf.minY + 12) - ef.minY), dx: dx, avoiding: hazards(app)) }
                }
            } else {
                // Not drawn yet (a lazy grid, a row off the end): look down the list, then back up it.
                scroll(list, by: i < 10 ? list.frame.height * 0.5 : -list.frame.height * 0.5, dx: dx, avoiding: hazards(app))
            }
        }
        return e.exists && isInside(e, list) && e.isHittable
    }
}
