use super::{LoaderBuild, VersionMatch, version_match};
use std::sync::Arc;

/// Keep the immutable catalog and only rebuild its index when the filter changes.
#[derive(Clone)]
pub struct LoaderOptions {
    builds: Arc<[LoaderBuild]>,
    rows: Arc<[usize]>,
    cursor: usize,
    stable_only: bool,
    stable_count: usize,
}

fn released(build: &LoaderBuild) -> bool {
    build.stable || build.recommended
}

impl LoaderOptions {
    /// An installed build can disappear from the catalog. Its replacement still needs a choice.
    pub(super) fn can_choose(builds: &[LoaderBuild], selected: Option<&str>) -> bool {
        match builds {
            [] => false,
            [only] => selected != Some(only.version.as_str()),
            _ => true,
        }
    }

    pub fn new(builds: Arc<[LoaderBuild]>, selected: Option<&str>) -> Self {
        let cursor = builds
            .iter()
            .position(|item| Some(item.version.as_str()) == selected)
            .unwrap_or(0);
        let stable_count = builds.iter().filter(|item| released(item)).count();

        Self {
            rows: (0..builds.len()).collect(),
            builds,
            cursor,
            stable_only: false,
            stable_count,
        }
    }

    pub fn filter(&mut self, query: &str, stable: bool, selected: Option<&str>) {
        let query = query.trim().to_lowercase();
        self.stable_only = stable && self.has_channels();
        let mut rows = Vec::with_capacity(self.builds.len());
        let mut exact = None;
        let mut cursor = 0;

        for (index, item) in self.builds.iter().enumerate() {
            if self.stable_only && !released(item) {
                continue;
            }

            if query.is_empty() {
                if Some(item.version.as_str()) == selected {
                    cursor = rows.len();
                }
            } else {
                match version_match(&item.version, &query) {
                    VersionMatch::Miss => continue,
                    VersionMatch::Exact if exact.is_none() => exact = Some(rows.len()),
                    _ => {}
                }
            }
            rows.push(index);
        }

        if let Some(i) = exact {
            rows[..=i].rotate_right(1);
        }
        self.rows = rows.into();
        self.cursor = cursor;
    }

    pub fn has_channels(&self) -> bool {
        self.stable_count > 0 && self.stable_count < self.builds.len()
    }

    pub fn catalog_count(&self) -> usize {
        self.builds.len()
    }

    pub fn channel_count(&self) -> usize {
        if self.stable_only {
            self.stable_count
        } else {
            self.catalog_count()
        }
    }

    pub fn stable_only(&self) -> bool {
        self.stable_only
    }

    pub fn count(&self) -> usize {
        self.rows.len()
    }

    pub fn get(&self, index: usize) -> Option<&LoaderBuild> {
        self.rows.get(index).map(|&i| &self.builds[i])
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn step(&mut self, delta: isize) {
        self.cursor = self
            .cursor
            .saturating_add_signed(delta)
            .min(self.count().saturating_sub(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> LoaderOptions {
        let builds = [
            ("1.10-beta", false, false),
            ("1.12", true, false),
            ("1.1", false, true),
            ("0.9", false, false),
        ]
        .map(|(version, stable, recommended)| LoaderBuild {
            version: version.into(),
            stable,
            recommended,
        });

        LoaderOptions::new(builds.into(), Some("0.9"))
    }

    #[test]
    fn search_preserves_case_folding_and_only_promotes_the_first_exact_build() {
        let builds = ["Mod-BETA", "Beta", "BETA", "İ", "i", "Ος"].map(|version| LoaderBuild {
            version: version.into(),
            stable: true,
            recommended: false,
        });
        let mut options = LoaderOptions::new(builds.into(), None);

        options.filter(" BeTa ", false, None);
        assert_eq!(&*options.rows, &[1, 0, 2]);
        options.filter("i", false, None);
        assert_eq!(&*options.rows, &[4, 3]);
        options.filter("i\u{307}", false, None);
        assert_eq!(&*options.rows, &[3]);
        options.filter("ΟΣ", false, None);
        assert_eq!(&*options.rows, &[5]);
    }

    #[test]
    fn loader_build_choice_keeps_unselected_and_delisted_versions_actionable() {
        let options = fixture();
        let only = &options.builds[..1];
        assert!(!LoaderOptions::can_choose(&[], None));
        assert!(!LoaderOptions::can_choose(only, Some("1.10-beta")));
        assert!(LoaderOptions::can_choose(only, None));
        assert!(LoaderOptions::can_choose(only, Some("obsolete")));
        assert!(LoaderOptions::can_choose(
            &options.builds,
            Some("1.10-beta")
        ));
    }

    #[test]
    fn exact_match_first_preserves_partial_order_and_resets_to_real_selection() {
        let mut options = fixture();
        assert_eq!(options.cursor(), 3);
        options.filter(" 1.1 ", false, Some("0.9"));
        assert_eq!(options.cursor(), 0);
        assert_eq!(options.get(0).unwrap().version, "1.1");
        assert_eq!(options.get(1).unwrap().version, "1.10-beta");
        assert_eq!(options.get(2).unwrap().version, "1.12");
        options.filter("BETa", false, None);
        assert_eq!(options.count(), 1);
        options.filter("", false, Some("0.9"));
        assert_eq!(options.cursor(), 3);
    }

    #[test]
    fn stable_filter_keeps_recommended_builds_and_handles_empty_results() {
        let mut options = fixture();
        options.filter("", true, Some("1.1"));
        assert_eq!(options.count(), 2);
        assert_eq!(options.cursor(), 1);
        options.step(1);
        assert_eq!(options.cursor(), 1);
        options.step(-3);
        assert_eq!(options.cursor(), 0);
        assert_eq!(options.get(0).unwrap().version, "1.12");
        options.filter("beta", true, None);
        options.step(1);
        assert!(options.get(options.cursor()).is_none());
        assert_eq!(options.channel_count(), 2);
        options.filter("beta", false, None);
        assert_eq!(options.channel_count(), 4);
        assert_eq!(options.get(options.cursor()).unwrap().version, "1.10-beta");
    }

    #[test]
    fn a_preview_only_catalog_never_filters_itself_away() {
        let mut options = LoaderOptions::new(
            [LoaderBuild {
                version: "preview".into(),
                stable: false,
                recommended: false,
            }]
            .into(),
            Some("missing"),
        );
        assert!(!options.has_channels());
        options.filter("", true, None);
        assert_eq!(options.channel_count(), 1);
        assert_eq!(options.get(options.cursor()).unwrap().version, "preview");
    }
}
