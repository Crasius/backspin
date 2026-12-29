//! Places and sizes in points, y running down.

/// A place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pos {
    pub x: f32,
    pub y: f32,
}

/// A width and a height.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub x: f32,
    pub y: f32,
}

/// A rectangle between two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub min: Pos,
    pub max: Pos,
}

impl Pos {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

impl Size {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub const fn square(side: f32) -> Self {
        Self { x: side, y: side }
    }

    #[must_use]
    pub fn times(self, by: f32) -> Self {
        Self::new(self.x * by, self.y * by)
    }
}

impl Rect {
    pub const fn new(min: Pos, max: Pos) -> Self {
        Self { min, max }
    }

    pub fn sized(min: Pos, size: Size) -> Self {
        Self { min, max: Pos::new(min.x + size.x, min.y + size.y) }
    }

    pub fn around(center: Pos, size: Size) -> Self {
        let (x, y) = (size.x * 0.5, size.y * 0.5);
        Self::new(Pos::new(center.x - x, center.y - y), Pos::new(center.x + x, center.y + y))
    }

    pub fn width(&self) -> f32 {
        self.max.x - self.min.x
    }

    pub fn height(&self) -> f32 {
        self.max.y - self.min.y
    }

    pub fn size(&self) -> Size {
        Size::new(self.width(), self.height())
    }

    pub fn center(&self) -> Pos {
        Pos::new(f32::midpoint(self.min.x, self.max.x), f32::midpoint(self.min.y, self.max.y))
    }

    #[must_use]
    pub fn shrink(self, by: f32) -> Self {
        Self::new(
            Pos::new(self.min.x + by, self.min.y + by),
            Pos::new(self.max.x - by, self.max.y - by),
        )
    }

    /// Moved down by `by`.
    #[must_use]
    pub fn lower(self, by: f32) -> Self {
        Self::sized(Pos::new(self.min.x, self.min.y + by), self.size())
    }

    #[must_use]
    pub const fn with_left(self, x: f32) -> Self {
        Self { min: Pos::new(x, self.min.y), ..self }
    }

    #[must_use]
    pub const fn with_top(self, y: f32) -> Self {
        Self { min: Pos::new(self.min.x, y), ..self }
    }

    #[must_use]
    pub const fn with_bottom(self, y: f32) -> Self {
        Self { max: Pos::new(self.max.x, y), ..self }
    }

    /// What lies in both.
    #[must_use]
    pub const fn cut(self, other: Self) -> Self {
        Self::new(
            Pos::new(self.min.x.max(other.min.x), self.min.y.max(other.min.y)),
            Pos::new(self.max.x.min(other.max.x), self.max.y.min(other.max.y)),
        )
    }

    pub fn holds(&self, at: Pos) -> bool {
        (self.min.x..=self.max.x).contains(&at.x) && (self.min.y..=self.max.y).contains(&at.y)
    }
}
