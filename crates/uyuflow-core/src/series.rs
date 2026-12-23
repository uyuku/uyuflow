//! Dense `[period][element]` storage for simulation results.

/// Row-major matrix: one row per reporting period, one column per element.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Series {
    data: Vec<f64>,
    cols: usize,
}

impl Series {
    pub fn new(cols: usize) -> Self {
        Self { data: Vec::new(), cols }
    }

    pub fn zeros(rows: usize, cols: usize) -> Self {
        Self { data: vec![0.0; rows * cols], cols }
    }

    pub fn rows(&self) -> usize {
        self.data.len().checked_div(self.cols).unwrap_or(0)
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    pub fn push_row(&mut self, row: &[f64]) {
        assert_eq!(row.len(), self.cols, "row width");
        self.data.extend_from_slice(row);
    }

    pub fn row(&self, period: usize) -> &[f64] {
        self.data.get(period * self.cols..(period + 1) * self.cols).unwrap_or(&[])
    }

    pub fn row_mut(&mut self, period: usize) -> &mut [f64] {
        &mut self.data[period * self.cols..(period + 1) * self.cols]
    }

    pub fn get(&self, period: usize, element: usize) -> Option<f64> {
        if element >= self.cols { None } else { self.data.get(period * self.cols + element).copied() }
    }

    /// Values of one element through time.
    pub fn column(&self, element: usize) -> impl Iterator<Item = f64> + '_ {
        let cols = self.cols.max(1);
        self.data.iter().skip(element.min(self.data.len())).step_by(cols).copied()
    }

    /// Range of the finite values of one row, or of all rows when `period` is `None`.
    pub fn range(&self, period: Option<usize>, map: impl Fn(f64) -> f64) -> Option<(f64, f64)> {
        let values = period.map_or(self.data.as_slice(), |p| self.row(p));
        finite_range(values.iter().map(|&v| map(v)))
    }
}

pub fn finite_range(values: impl IntoIterator<Item = f64>) -> Option<(f64, f64)> {
    values
        .into_iter()
        .filter(|v| v.is_finite())
        .fold(None, |acc, v| Some(acc.map_or((v, v), |(lo, hi): (f64, f64)| (lo.min(v), hi.max(v)))))
}

/// `H:MM`, or `H:MM:SS` when seconds matter.
pub fn format_clock(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    if s == 0 { format!("{h}:{m:02}") } else { format!("{h}:{m:02}:{s:02}") }
}
