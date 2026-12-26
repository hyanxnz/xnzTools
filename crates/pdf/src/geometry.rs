//! Page boxes, rotation and the transforms between what the file says and what the reader sees.

use crate::doc::{A4, get_int, real, rect};
use lopdf::{Dictionary, Document, Object};

pub const MM: f64 = 72.0 / 25.4;

/// `[a b c d e f]` as in the `cm` operator: x' = a·x + c·y + e, y' = b·x + d·y + f.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix(pub [f64; 6]);

impl Matrix {
    pub fn translate(x: f64, y: f64) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, x, y])
    }
    pub fn scale(s: f64) -> Self {
        Self([s, 0.0, 0.0, s, 0.0, 0.0])
    }
    /// Counterclockwise, in degrees.
    pub fn rotate(degrees: f64) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self([c, s, -s, c, 0.0, 0.0])
    }
    /// Applies `self` first, then `next`.
    pub fn then(self, next: Self) -> Self {
        let ([a, b, c, d, e, f], [g, h, i, j, k, l]) = (self.0, next.0);
        Self([a * g + b * i, a * h + b * j, c * g + d * i, c * h + d * j, e * g + f * i + k, e * h + f * j + l])
    }
    pub fn apply(self, x: f64, y: f64) -> (f64, f64) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }
    /// `None` when the matrix collapses the plane.
    pub fn invert(self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if !det.is_finite() || det.abs() < 1e-12 {
            return None;
        }
        Some(Self([d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det]))
    }
    /// The axis-aligned box around a transformed rectangle.
    pub fn bounds(self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        let corners = [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].map(|(x, y)| self.apply(x, y));
        corners
            .iter()
            .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |r, (x, y)| [r[0].min(*x), r[1].min(*y), r[2].max(*x), r[3].max(*y)])
    }
}

/// Operands of a `cm`, `Td`, ... operator.
pub fn operands(values: &[f64]) -> String {
    let mut out = String::new();
    for v in values {
        // Six decimals: rotation matrices are multiplied by coordinates in the thousands.
        let text = format!("{v:.6}");
        let text = if text.contains('.') { text.trim_end_matches('0').trim_end_matches('.') } else { &text };
        out.push_str(if text == "-0" { "0" } else { text });
        out.push(' ');
    }
    out
}

/// The visible part of a page and how it is turned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageBox {
    pub rect: [f64; 4],
    /// Clockwise: 0, 90, 180 or 270.
    pub rotate: i64,
}

impl PageBox {
    pub fn of(doc: &Document, page: &Dictionary) -> Self {
        let media = rect(doc, page, b"MediaBox").unwrap_or(A4);
        let crop = rect(doc, page, b"CropBox").unwrap_or(media);
        let both = [crop[0].max(media[0]), crop[1].max(media[1]), crop[2].min(media[2]), crop[3].min(media[3])];
        let visible = if both[2] - both[0] >= 1.0 && both[3] - both[1] >= 1.0 { both } else { media };
        let rotate = get_int(doc, page, b"Rotate").unwrap_or(0).rem_euclid(360);
        Self { rect: visible, rotate: if rotate % 90 == 0 { rotate } else { 0 } }
    }

    /// Width and height as displayed, in points.
    pub fn size(&self) -> (f64, f64) {
        let [x0, y0, x1, y1] = self.rect;
        if self.rotate % 180 == 0 { (x1 - x0, y1 - y0) } else { (y1 - y0, x1 - x0) }
    }

    /// Maps the page as displayed (origin at its bottom left, y up) to the page's own coordinates.
    pub fn display_to_page(&self) -> Matrix {
        let [x0, y0, x1, y1] = self.rect;
        Matrix(match self.rotate {
            90 => [0.0, 1.0, -1.0, 0.0, x1, y0],
            180 => [-1.0, 0.0, 0.0, -1.0, x1, y1],
            270 => [0.0, -1.0, 1.0, 0.0, x0, y1],
            _ => [1.0, 0.0, 0.0, 1.0, x0, y0],
        })
    }
}

/// Portrait paper size in points.
pub fn paper(name: &str) -> (f64, f64) {
    match name {
        "letter" => (612.0, 792.0),
        _ => (A4[2], A4[3]),
    }
}

/// `[0 0 w h]`.
pub fn page_rect(w: f64, h: f64) -> Object {
    Object::Array(vec![real(0.0), real(0.0), real(w), real(h)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn display_corners_map_to_page_corners() {
        let at = |rotate| PageBox { rect: [10.0, 20.0, 110.0, 220.0], rotate };
        // Where the page's own top-left corner (10, 220) shows up when turned clockwise.
        for (rotate, shown) in [(0, (0.0, 200.0)), (90, (200.0, 100.0)), (180, (100.0, 0.0)), (270, (0.0, 0.0))] {
            let (x, y) = shown;
            assert!(close(at(rotate).display_to_page().apply(x, y), (10.0, 220.0)), "{rotate}");
        }
        assert_eq!(at(90).size(), (200.0, 100.0));
    }

    #[test]
    fn matrices_compose_and_invert() {
        let m = Matrix::rotate(30.0).then(Matrix::scale(2.0)).then(Matrix::translate(5.0, -3.0));
        let (x, y) = m.apply(7.0, 11.0);
        assert!(close(m.invert().unwrap().apply(x, y), (7.0, 11.0)));
        assert!(Matrix([1.0, 2.0, 2.0, 4.0, 0.0, 0.0]).invert().is_none());
        assert_eq!(operands(&[1.0, -0.0000001, 0.5, 100.0]), "1 0 0.5 100 ");
    }
}
