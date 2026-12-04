// 1.1, 1.1f, 1.1n: the column widths shared by the project list's header and rows.

//! [`ListColumns`]: one set of column positions for the current width, so the header and
//! every row line up (spec: UI rules 16).

/// One column: its left edge and width in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Column {
    pub left: f32,
    pub width: f32,
}

impl Column {
    /// Returns the right edge.
    pub fn right(&self) -> f32 {
        self.left + self.width
    }
}

/// The columns of the project list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ListColumns {
    pub chevron: Column,
    pub dot: Column,
    pub name: Column,
    pub runtime: Column,
    pub server: Column,
    /// Only on a wide window.
    pub port: Option<Column>,
    /// Only on a wide window.
    pub on_start: Option<Column>,
    pub status: Column,
    pub actions: Column,
}

impl ListColumns {
    /// From this content-area width the list shows the Port and On start columns.
    pub const WIDE_FROM: f32 = 1400.0;
    const GAP: f32 = 10.0;
    const PADDING: f32 = 12.0;
    /// Room for Open, Stop, the terminal icon, Share and ··· (design updates AG.4).
    const ACTIONS: f32 = 232.0;

    /// Lays out the columns of a list.
    ///
    /// * `left` - the list's left edge.
    /// * `width` - the list's width.
    /// * `wide` - whether to add the Port and On start columns.
    ///
    /// Returns the columns; the name column takes the width the others leave.
    pub fn new(left: f32, width: f32, wide: bool) -> ListColumns {
        let mut fixed: Vec<f32> = vec![26.0, 10.0, 92.0, 82.0];
        if wide {
            fixed.push(64.0);
            fixed.push(170.0);
        }
        fixed.push(92.0);
        fixed.push(Self::ACTIONS);
        let gaps = Self::GAP * fixed.len() as f32;
        let name_width = (width - Self::PADDING * 2.0 - gaps - fixed.iter().sum::<f32>()).max(80.0);

        let mut x = left + Self::PADDING;
        let mut next = |column_width: f32| {
            let column = Column {
                left: x,
                width: column_width,
            };
            x += column_width + Self::GAP;
            column
        };
        let chevron = next(26.0);
        let dot = next(10.0);
        let name = next(name_width);
        let runtime = next(92.0);
        let server = next(82.0);
        let port = if wide { Some(next(64.0)) } else { None };
        let on_start = if wide { Some(next(170.0)) } else { None };
        let status = next(92.0);
        let actions = next(Self::ACTIONS);
        ListColumns {
            chevron,
            dot,
            name,
            runtime,
            server,
            port,
            on_start,
            status,
            actions,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_fill_the_width() {
        let columns = ListColumns::new(0.0, 836.0, false);
        assert_eq!(columns.actions.right(), 836.0 - 12.0);
        assert!(columns.port.is_none());
        let wide = ListColumns::new(0.0, 1336.0, true);
        assert_eq!(wide.actions.right(), 1336.0 - 12.0);
        assert!(wide.on_start.is_some());
    }
}
