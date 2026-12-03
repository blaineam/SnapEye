import Foundation

/// A rectangle in pixels; mirrors `snapeye-core::target::Rect`.
public struct PixelRect: Equatable, Codable {
    public var x, y: Int
    public var width, height: Int
    public init(x: Int, y: Int, width: Int, height: Int) { self.x = x; self.y = y; self.width = width; self.height = height }

    public init(corner a: (Int, Int), _ b: (Int, Int)) {
        self.init(x: min(a.0, b.0), y: min(a.1, b.1), width: abs(a.0 - b.0), height: abs(a.1 - b.1))
    }
    public var isEmpty: Bool { width <= 0 || height <= 0 }

    public func intersect(_ bounds: PixelRect) -> PixelRect? {
        let x0 = max(x, bounds.x), y0 = max(y, bounds.y)
        let x1 = min(x + width, bounds.x + bounds.width), y1 = min(y + height, bounds.y + bounds.height)
        return x1 > x0 && y1 > y0 ? PixelRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0) : nil
    }
}
