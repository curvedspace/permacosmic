// SPDX-License-Identifier: MPL-2.0

//! The site map: area outlines and planting positions, in metres.
//!
//! Map coordinates are metres, with x growing east and y growing south, like the
//! screen, so the map is drawn north up.

use std::collections::HashMap;

/// A position on the map, in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    #[must_use]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[must_use]
    pub fn distance(self, other: Self) -> f32 {
        (self.x - other.x).hypot(self.y - other.y)
    }
}

/// An optional picture under the map, such as an aerial photo or a sketch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Background {
    /// How wide the picture is on the ground, in metres.
    pub width_m: f32,
    /// The picture's size in pixels, for its aspect ratio.
    pub width_px: u32,
    pub height_px: u32,
}

impl Background {
    /// The picture's height on the ground, in metres.
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "image sizes are far below 2^24")]
    pub fn height_m(&self) -> f32 {
        if self.width_px == 0 {
            return 0.0;
        }
        self.width_m * self.height_px as f32 / self.width_px as f32
    }
}

/// Where things are on the map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SiteMap {
    /// Area outlines by area id; each has at least three corners.
    pub outlines: HashMap<i64, Vec<Point>>,
    /// Planting positions by planting id.
    pub positions: HashMap<i64, Point>,
    pub background: Option<Background>,
}

impl SiteMap {
    /// The smallest rectangle holding everything on the map, as its two corners.
    #[must_use]
    pub fn bounds(&self) -> Option<(Point, Point)> {
        let mut points: Vec<Point> = self
            .outlines
            .values()
            .flatten()
            .chain(self.positions.values())
            .copied()
            .collect();
        if let Some(background) = self.background {
            points.push(Point::new(0.0, 0.0));
            points.push(Point::new(background.width_m, background.height_m()));
        }
        bounds(&points)
    }
}

/// The smallest rectangle holding `points`, as its two corners.
#[must_use]
pub fn bounds(points: &[Point]) -> Option<(Point, Point)> {
    let first = *points.first()?;
    Some(points.iter().fold((first, first), |(min, max), p| {
        (
            Point::new(min.x.min(p.x), min.y.min(p.y)),
            Point::new(max.x.max(p.x), max.y.max(p.y)),
        )
    }))
}

/// A polygon's area in square metres.
#[must_use]
pub fn polygon_area(points: &[Point]) -> f32 {
    let twice: f32 = points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum();
    twice.abs() / 2.0
}

/// Whether `point` lies inside the polygon.
#[must_use]
pub fn contains(points: &[Point], point: Point) -> bool {
    let mut inside = false;
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
    }
    inside
}

/// A point inside or near the middle of a polygon, for its label.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "outlines have few corners")]
pub fn label_point(points: &[Point]) -> Point {
    let area = polygon_area(points);
    if area > f32::EPSILON {
        // The centroid, from the signed area.
        let mut cx = 0.0;
        let mut cy = 0.0;
        let mut signed = 0.0;
        for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
            let cross = a.x * b.y - b.x * a.y;
            cx += (a.x + b.x) * cross;
            cy += (a.y + b.y) * cross;
            signed += cross;
        }
        let centroid = Point::new(cx / (3.0 * signed), cy / (3.0 * signed));
        if contains(points, centroid) {
            return centroid;
        }
    }
    let n = points.len().max(1) as f32;
    let sum = points
        .iter()
        .fold(Point::default(), |s, p| Point::new(s.x + p.x, s.y + p.y));
    Point::new(sum.x / n, sum.y / n)
}

/// Stores corners as text, such as `0,0 12.5,0 12.5,4`.
#[must_use]
pub fn encode_points(points: &[Point]) -> String {
    points
        .iter()
        .map(|p| format!("{},{}", p.x, p.y))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reads corners stored by [`encode_points`], skipping anything malformed.
#[must_use]
pub fn decode_points(text: &str) -> Vec<Point> {
    text.split_whitespace()
        .filter_map(|pair| {
            let (x, y) = pair.split_once(',')?;
            Some(Point::new(x.parse().ok()?, y.parse().ok()?))
        })
        .collect()
}

/// A screen position or size, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixels {
    pub x: f32,
    pub y: f32,
}

/// How the map is shown: which point is in the middle and how many pixels a metre is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub center: Point,
    pub scale: f32,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            center: Point::default(),
            scale: 20.0,
        }
    }
}

impl Viewport {
    pub const MIN_SCALE: f32 = 0.5;
    pub const MAX_SCALE: f32 = 400.0;

    /// The screen position of a map point, in a canvas of `size`.
    #[must_use]
    pub fn to_screen(self, point: Point, size: Pixels) -> Pixels {
        Pixels {
            x: size.x / 2.0 + (point.x - self.center.x) * self.scale,
            y: size.y / 2.0 + (point.y - self.center.y) * self.scale,
        }
    }

    /// The map point under a screen position, in a canvas of `size`.
    #[must_use]
    pub fn to_map(self, screen: Pixels, size: Pixels) -> Point {
        Point::new(
            self.center.x + (screen.x - size.x / 2.0) / self.scale,
            self.center.y + (screen.y - size.y / 2.0) / self.scale,
        )
    }

    /// The spacing of the grid at this zoom, in metres: a round number about 40 pixels
    /// apart on screen.
    #[must_use]
    pub fn grid_step(self) -> f32 {
        nice_length(40.0 / self.scale)
    }

    /// Moves the map by a screen distance.
    pub fn pan(&mut self, by: Pixels) {
        self.center.x -= by.x / self.scale;
        self.center.y -= by.y / self.scale;
    }

    /// Zooms by `factor`, keeping the map point under `screen` where it is.
    pub fn zoom_at(&mut self, factor: f32, screen: Pixels, size: Pixels) {
        let anchor = self.to_map(screen, size);
        self.scale = (self.scale * factor).clamp(Self::MIN_SCALE, Self::MAX_SCALE);
        let moved = self.to_map(screen, size);
        self.center.x += anchor.x - moved.x;
        self.center.y += anchor.y - moved.y;
    }

    /// Shows the rectangle between `min` and `max` as large as fits, with a margin.
    pub fn fit(&mut self, (min, max): (Point, Point), size: Pixels) {
        const MARGIN: f32 = 0.9;
        self.center = Point::new(f32::midpoint(min.x, max.x), f32::midpoint(min.y, max.y));
        let width = (max.x - min.x).max(1.0);
        let height = (max.y - min.y).max(1.0);
        self.scale = ((size.x / width).min(size.y / height) * MARGIN)
            .clamp(Self::MIN_SCALE, Self::MAX_SCALE);
    }
}

/// The grid point nearest to `point`, on a grid `step` metres apart.
#[must_use]
pub fn snap(point: Point, step: f32) -> Point {
    if !step.is_finite() || step <= 0.0 {
        return point;
    }
    Point::new(
        (point.x / step).round() * step,
        (point.y / step).round() * step,
    )
}

/// A round length, in metres, about `target` long: 1, 2 or 5 times a power of ten.
#[must_use]
pub fn nice_length(target: f32) -> f32 {
    if !target.is_finite() || target <= 0.0 {
        return 1.0;
    }
    let magnitude = 10_f32.powf(target.log10().floor());
    let step = target / magnitude;
    let nice = if step < 1.5 {
        1.0
    } else if step < 3.5 {
        2.0
    } else if step < 7.5 {
        5.0
    } else {
        10.0
    };
    nice * magnitude
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: f32) -> Vec<Point> {
        vec![
            Point::new(0.0, 0.0),
            Point::new(size, 0.0),
            Point::new(size, size),
            Point::new(0.0, size),
        ]
    }

    #[test]
    fn polygons_have_area_and_insides() {
        let square = square(10.0);
        assert!((polygon_area(&square) - 100.0).abs() < 1e-4);
        assert!(contains(&square, Point::new(5.0, 5.0)));
        assert!(!contains(&square, Point::new(11.0, 5.0)));
        assert_eq!(label_point(&square), Point::new(5.0, 5.0));

        // An L shape's centroid lies outside it, so its label moves inside.
        let l_shape = vec![
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 1.0),
            Point::new(1.0, 1.0),
            Point::new(1.0, 10.0),
            Point::new(0.0, 10.0),
        ];
        assert!((polygon_area(&l_shape) - 19.0).abs() < 1e-4);
        assert!(!contains(&l_shape, Point::new(5.0, 5.0)));
    }

    #[test]
    fn points_survive_storage() {
        let points = vec![Point::new(0.0, -1.5), Point::new(12.25, 3.0)];
        assert_eq!(decode_points(&encode_points(&points)), points);
        assert_eq!(
            decode_points("1,2 junk 3,x 4,5"),
            vec![Point::new(1.0, 2.0), Point::new(4.0, 5.0)]
        );
    }

    #[test]
    fn viewport_maps_both_ways_and_zooms_in_place() {
        let size = Pixels { x: 800.0, y: 600.0 };
        let mut view = Viewport::default();
        let screen = Pixels { x: 100.0, y: 50.0 };
        let point = view.to_map(screen, size);
        assert_eq!(view.to_screen(point, size), screen);

        view.zoom_at(2.0, screen, size);
        assert!((view.scale - 40.0).abs() < 1e-4);
        let after = view.to_screen(point, size);
        assert!((after.x - screen.x).abs() < 1e-3 && (after.y - screen.y).abs() < 1e-3);

        view.pan(Pixels { x: 40.0, y: 0.0 });
        let panned = view.to_screen(point, size);
        assert!((panned.x - (screen.x + 40.0)).abs() < 1e-3);
    }

    #[test]
    fn fitting_shows_everything() {
        let size = Pixels { x: 800.0, y: 600.0 };
        let mut view = Viewport::default();
        view.fit((Point::new(0.0, 0.0), Point::new(40.0, 10.0)), size);
        assert_eq!(view.center, Point::new(20.0, 5.0));
        assert!(
            (view.scale - 18.0).abs() < 1e-4,
            "800 px / 40 m, less the margin"
        );
    }

    #[test]
    fn map_bounds_include_the_background() {
        let mut map = SiteMap::default();
        assert_eq!(map.bounds(), None);
        map.positions.insert(1, Point::new(-5.0, 2.0));
        map.background = Some(Background {
            width_m: 50.0,
            width_px: 1000,
            height_px: 500,
        });
        assert_eq!(
            map.bounds(),
            Some((Point::new(-5.0, 0.0), Point::new(50.0, 25.0)))
        );
    }

    #[test]
    fn points_snap_to_the_nearest_grid_point() {
        assert_eq!(snap(Point::new(1.2, -3.7), 1.0), Point::new(1.0, -4.0));
        assert_eq!(snap(Point::new(7.4, 12.6), 5.0), Point::new(5.0, 15.0));
        assert_eq!(snap(Point::new(1.26, 0.74), 0.5), Point::new(1.5, 0.5));
        assert_eq!(snap(Point::new(1.2, 3.4), 0.0), Point::new(1.2, 3.4));

        // Zooming in makes the grid, and so the snapping, finer.
        let mut view = Viewport::default();
        assert!(
            (view.grid_step() - 2.0).abs() < 1e-6,
            "20 px/m: a line every 2 m"
        );
        view.scale = 80.0;
        assert!((view.grid_step() - 0.5).abs() < 1e-6);
    }

    #[test]
    fn nice_lengths() {
        assert!((nice_length(0.8) - 1.0).abs() < 1e-6);
        assert!((nice_length(3.0) - 2.0).abs() < 1e-6);
        assert!((nice_length(40.0) - 50.0).abs() < 1e-4);
        assert!((nice_length(80.0) - 100.0).abs() < 1e-3);
    }
}
