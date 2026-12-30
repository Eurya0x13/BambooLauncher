//! Build section offsets from visible wheel rows, including gaps for pinned and undated rows.
use super::Version;
use bamboo_ui_widgets::index_bar::IndexBar;
use chrono::{DateTime, Datelike};

pub(super) struct Years {
    pub bar: IndexBar,
    starts: Vec<usize>,
}

impl Years {
    pub fn new(directory: &[Version], indices: &[usize], query: &str) -> Option<Self> {
        const MIN_ROWS: usize = 8;
        if !query.is_empty() || indices.len() < MIN_ROWS {
            return None;
        }

        let mut years = Vec::new();
        let mut starts = Vec::new();
        let mut valid = 0;
        for (row, &index) in indices.iter().enumerate() {
            let Some(version) = directory.get(index) else {
                continue;
            };
            let Ok(date) = DateTime::parse_from_rfc3339(&version.release_time) else {
                continue;
            };
            if version.id.trim().is_empty() || date.year() <= 0 {
                continue;
            }

            valid += 1;
            if !years.contains(&date.year()) {
                years.push(date.year());
                starts.push(row);
            }
        }

        if valid < MIN_ROWS || years.len() < 2 {
            return None;
        }
        Some(Self {
            bar: IndexBar::new(years.into_iter().map(|year| year.to_string().into())),
            starts,
        })
    }

    pub fn row(&self, index: usize) -> Option<usize> {
        self.starts.get(index).copied()
    }

    pub fn preview(&self) -> Option<usize> {
        self.row(self.bar.preview()?)
    }

    pub fn group(&self, row: usize) -> usize {
        self.starts.partition_point(|&i| i <= row).saturating_sub(1)
    }

    pub fn adjacent(&self, row: usize, next: bool) -> Option<usize> {
        let after = self.starts.partition_point(|&i| i <= row);
        self.row(if next { after } else { after.checked_sub(2)? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(year: i32) -> Version {
        Version {
            id: year.to_string(),
            kind: "release".into(),
            release_time: format!("{year}-01-01T00:00:00Z"),
            url: String::new(),
            sha1: String::new(),
        }
    }

    #[test]
    fn offsets_follow_filtered_rows_skipping_pin_and_bad_dates() {
        let mut versions = (2016..=2025).rev().map(entry).collect::<Vec<_>>();
        versions[0].release_time = "2025-13-01T00:00:00Z".into();
        versions[2] = entry(2024);
        let rows = [versions.len(), 0, 1, 2, 4, 5, 6, 7, 8, 9];
        let years = Years::new(&versions, &rows, "").unwrap();
        assert_eq!(years.starts, [2, 4, 5, 6, 7, 8, 9]);
        assert_eq!(years.adjacent(0, true), Some(2));
        assert_eq!(years.adjacent(3, true), Some(4));
        assert_eq!(years.adjacent(4, false), Some(2));
        assert_eq!(years.adjacent(9, true), None);
        assert_eq!(years.group(3), 0);
        assert_eq!(years.group(4), 1);
        assert!(Years::new(&versions, &rows[..9], "").is_none());
        assert!(Years::new(&versions, &rows, "1").is_none());
        assert!(Years::new(&vec![entry(2026); 10], &rows, "").is_none());
    }
}
