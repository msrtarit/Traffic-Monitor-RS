//! Where things go: items inside the window, and the window on the taskbar.
//! All values are physical pixels relative to the taskbar.

use crate::config::Side;

/// Measured text widths of one item.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub label: i32,
    pub value: i32,
}

/// Where one item is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Places items in columns of two (or in one row) and returns the slots and
/// the total width. A single item left in the last column is centred.
pub fn arrange(
    cells: &[Cell],
    height: i32,
    gap: i32,
    padding: i32,
    single_row: bool,
) -> (Vec<Slot>, i32) {
    let per_column = if single_row { 1 } else { 2 };
    let mut slots = Vec::with_capacity(cells.len());
    let mut x = padding;
    for column in cells.chunks(per_column) {
        let width = column.iter().map(|c| c.label + c.value).max().unwrap_or(0);
        let row = height / column.len() as i32;
        for i in 0..column.len() {
            slots.push(Slot {
                x,
                y: row * i as i32,
                width,
                height: row,
            });
        }
        x += width + gap;
    }
    let total = if cells.is_empty() {
        0
    } else {
        x - gap + padding
    };
    (slots, total)
}

/// Horizontal extent `[left, right)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub left: i32,
    pub right: i32,
}

/// What is known about the taskbar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    pub width: i32,
    pub height: i32,
    pub dpi: i32,
    /// Left edge of the notification area, if Windows reports one.
    pub tray_left: Option<i32>,
    /// Height of the visible strip; smaller than `height` on touch devices.
    pub strip_height: i32,
    /// Icons are centred rather than left-aligned.
    pub centered: bool,
    /// The widgets button takes up the left corner.
    pub widgets: bool,
    /// Other programs' windows living in the taskbar.
    pub others: Vec<Span>,
}

impl Bar {
    pub fn scale(&self, px: i32) -> i32 {
        px * self.dpi / 96
    }
}

/// Room for the widgets button, in 96-dpi pixels.
const WIDGETS_WIDTH: i32 = 160;
/// Fallback width of the notification area, in 96-dpi pixels.
const TRAY_WIDTH: i32 = 240;

/// Picks the left edge for a window of `width`.
pub fn place(bar: &Bar, width: i32, side: Side, offset: i32) -> i32 {
    let gap = bar.scale(2);
    // With left-aligned icons the left corner holds the Start button, so the
    // only free place is next to the notification area.
    let from_left = side == Side::Left && bar.centered;
    let mut x = if from_left {
        gap + if bar.widgets {
            bar.scale(WIDGETS_WIDTH)
        } else {
            0
        }
    } else {
        let tray = bar.tray_left.unwrap_or(bar.width - bar.scale(TRAY_WIDTH));
        tray - gap - width
    };
    x += bar.scale(offset);

    // Step past other programs' taskbar windows, always in the same direction
    // so that this ends.
    let mut others = bar.others.clone();
    others.sort_by_key(|o| if from_left { o.left } else { -o.right });
    for o in others {
        if x < o.right && o.left < x + width {
            x = if from_left {
                o.right + gap
            } else {
                o.left - gap - width
            };
        }
    }
    x.clamp(0, (bar.width - width).max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar() -> Bar {
        Bar {
            width: 2360,
            height: 40,
            dpi: 120,
            tray_left: Some(2070),
            strip_height: 40,
            centered: true,
            widgets: false,
            others: vec![],
        }
    }

    const CELL: Cell = Cell {
        label: 20,
        value: 60,
    };

    #[test]
    fn four_items_make_two_columns() {
        let wide = Cell {
            label: 30,
            value: 70,
        };
        let (slots, width) = arrange(&[CELL, wide, CELL, CELL], 40, 10, 5, false);
        let pos: Vec<_> = slots
            .iter()
            .map(|s| (s.x, s.y, s.width, s.height))
            .collect();
        assert_eq!(
            pos,
            [
                (5, 0, 100, 20),
                (5, 20, 100, 20),
                (115, 0, 80, 20),
                (115, 20, 80, 20)
            ]
        );
        assert_eq!(width, 200);
    }

    #[test]
    fn odd_item_uses_the_full_height() {
        let (slots, _) = arrange(&[CELL, CELL, CELL], 40, 10, 5, false);
        assert_eq!((slots[2].y, slots[2].height), (0, 40));
    }

    #[test]
    fn single_row_and_empty() {
        let (slots, width) = arrange(&[CELL, CELL], 40, 10, 5, true);
        assert!(slots.iter().all(|s| s.y == 0 && s.height == 40));
        assert_eq!(width, 5 + 80 + 10 + 80 + 5);
        assert_eq!(arrange(&[], 40, 10, 5, false), (vec![], 0));
    }

    #[test]
    fn sides_widgets_and_offset() {
        assert_eq!(place(&bar(), 180, Side::Left, 0), 2);
        assert_eq!(place(&bar(), 180, Side::Right, 0), 2070 - 2 - 180);
        assert_eq!(place(&bar(), 180, Side::Left, 100), 2 + 125);
        let widgets = Bar {
            widgets: true,
            ..bar()
        };
        assert_eq!(place(&widgets, 180, Side::Left, 0), 2 + 200);
    }

    #[test]
    fn left_aligned_icons_force_the_right_side() {
        let left_icons = Bar {
            centered: false,
            ..bar()
        };
        assert_eq!(
            place(&left_icons, 180, Side::Left, 0),
            place(&bar(), 180, Side::Right, 0)
        );
    }

    #[test]
    fn steps_past_other_windows() {
        let mut b = bar();
        b.others = vec![
            Span {
                left: 190,
                right: 300,
            },
            Span {
                left: 2,
                right: 185,
            },
        ];
        assert_eq!(place(&b, 180, Side::Left, 0), 302);
        b.others = vec![Span {
            left: 1900,
            right: 2068,
        }];
        assert_eq!(place(&b, 180, Side::Right, 0), 1900 - 2 - 180);
    }

    #[test]
    fn never_leaves_the_taskbar() {
        assert_eq!(place(&bar(), 180, Side::Left, -500), 0);
        assert_eq!(place(&bar(), 180, Side::Left, 4000), 2360 - 180);
        assert_eq!(place(&bar(), 9000, Side::Right, 0), 0);
        let no_tray = Bar {
            tray_left: None,
            ..bar()
        };
        assert_eq!(place(&no_tray, 180, Side::Right, 0), 2360 - 300 - 2 - 180);
    }
}
