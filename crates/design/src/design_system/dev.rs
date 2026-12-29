//! Preview design changes without mutating preferences or the compiled palette.
//! Parsing runs off the UI thread. Only a complete, validated snapshot is installed.
use super::{Appearance, tokens::*};
use anyhow::{Context as _, Result, ensure};
use gpui_kit::{FontWeight, Hsla, Pixels, px, rgb, rgba};
use std::{
    cell::RefCell,
    collections::HashMap,
    fs::File,
    io::{ErrorKind, Read},
    path::PathBuf,
    sync::LazyLock,
};
use toml::Table;

static SPEC: LazyLock<Table> = LazyLock::new(|| {
    toml::from_str(include_str!("../../../../ui/assets/design/tokens.toml"))
        .expect("the bundled token file was validated by build.rs")
});

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub control: Pixels,
    pub panel: Pixels,
    pub floating: Pixels,
    pub chip: Pixels,
    pub sm: Pixels,
    pub spacing: [Pixels; 3],
}

impl Default for Geometry {
    fn default() -> Self {
        Self {
            control: RADIUS_CONTROL,
            panel: RADIUS_PANEL,
            floating: RADIUS_FLOATING,
            chip: RADIUS_CHIP,
            sm: RADIUS_SM,
            spacing: [SPACE_S1, SPACE_S2, SPACE_S3],
        }
    }
}

#[derive(Default)]
pub struct Snapshot {
    dark: Vec<(String, Hsla)>,
    light: Vec<(String, Hsla)>,
    geometry: Geometry,
    text: HashMap<String, (Pixels, Pixels, FontWeight)>,
}

thread_local! {
    static PREVIEW: RefCell<Snapshot> = RefCell::default();
}

pub(super) fn geometry() -> Geometry {
    PREVIEW.with_borrow(|preview| preview.geometry)
}

pub(super) fn typography(role: &str) -> Option<(Pixels, Pixels, FontWeight)> {
    PREVIEW.with_borrow(|preview| preview.text.get(role).copied())
}

pub fn palette(mode: Appearance, mut base: Palette) -> Palette {
    PREVIEW.with_borrow(|preview| {
        let roles = match mode {
            Appearance::Light => &preview.light,
            Appearance::Dark => &preview.dark,
        };
        for (role, value) in roles {
            base.set_role(role, *value);
        }
    });
    base
}

impl Snapshot {
    pub fn install(self) {
        PREVIEW.replace(self);
    }

    fn parse(bytes: &[u8]) -> Result<Self> {
        let input: Table = toml::from_str(std::str::from_utf8(bytes)?)?;
        ensure!(!input.is_empty(), "empty token file");
        let mut next = Self::default();
        let mut has_override = false;
        for (section, value) in &input {
            ensure!(
                SPEC.contains_key(section),
                "unknown token section {section}"
            );
            match section.as_str() {
                "theme" => {
                    let table = value.as_table().context("expected a theme table")?;
                    for (key, mode) in table {
                        ensure!(
                            SPEC["theme"].get(key.as_str()).is_some(),
                            "unknown theme.{key}"
                        );
                        let colors = match key.as_str() {
                            "dark" => &mut next.dark,
                            "light" => &mut next.light,
                            _ => {
                                ensure!(
                                    mode == &SPEC["theme"][key.as_str()],
                                    "theme.{key} requires a rebuild"
                                );
                                continue;
                            }
                        };
                        for (role, hex) in mode.as_table().context("expected a palette")? {
                            let invalid = || format!("invalid theme.{key}.{role}");
                            ensure!(
                                SPEC["theme"][key.as_str()].get(role.as_str()).is_some(),
                                "{}",
                                invalid()
                            );
                            let alpha = Palette::uses_alpha(role);
                            let digits = hex
                                .as_str()
                                .and_then(|s| s.strip_prefix('#'))
                                .filter(|s| s.len() == if alpha { 8 } else { 6 })
                                .filter(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
                                .with_context(invalid)?;
                            let bits = u32::from_str_radix(digits, 16)?;
                            let color = if alpha { rgba(bits) } else { rgb(bits) };
                            colors.push((role.clone(), color.into()));
                            has_override = true;
                        }
                    }
                }
                "radius" | "space" => {
                    let g = &mut next.geometry;
                    for (name, number) in value.as_table().context("expected a length table")? {
                        let invalid = || format!("invalid {section}.{name}");
                        ensure!(
                            SPEC[section.as_str()].get(name.as_str()).is_some(),
                            "{}",
                            invalid()
                        );
                        let target = match (section.as_str(), name.as_str()) {
                            ("radius", "control") => &mut g.control,
                            ("radius", "panel") => &mut g.panel,
                            ("radius", "floating") => &mut g.floating,
                            ("radius", "chip") => &mut g.chip,
                            ("radius", "sm") => &mut g.sm,
                            ("space", "s1") => &mut g.spacing[0],
                            ("space", "s2") => &mut g.spacing[1],
                            ("space", "s3") => &mut g.spacing[2],
                            _ => {
                                ensure!(
                                    number == &SPEC[section.as_str()][name.as_str()],
                                    "{section}.{name} requires a rebuild"
                                );
                                continue;
                            }
                        };
                        let length = number
                            .as_integer()
                            .filter(|n| (0..=128).contains(n))
                            .with_context(invalid)?;
                        *target = px(length as f32);
                        has_override = true;
                    }
                }
                "typography" => {
                    for (role, style) in value.as_table().context("expected typography table")? {
                        if role == "inline_center" {
                            ensure!(
                                style == &SPEC["typography"]["inline_center"],
                                "typography.inline_center requires a rebuild"
                            );
                            continue;
                        }
                        let invalid = || format!("invalid typography.{role}");
                        let base = SPEC["typography"]
                            .get(role.as_str())
                            .with_context(invalid)?;
                        let style = style.as_table().with_context(invalid)?;
                        ensure!(
                            style.keys().all(|k| base.get(k.as_str()).is_some()),
                            "{}",
                            invalid()
                        );
                        ensure!(
                            style
                                .get("family")
                                .is_none_or(|family| family == &base["family"]),
                            "typography.{role}.family requires a rebuild"
                        );
                        ensure!(
                            style.contains_key("metrics") || style.contains_key("weight"),
                            "{}",
                            invalid()
                        );
                        has_override = true;
                        let metrics = style
                            .get("metrics")
                            .unwrap_or(&base["metrics"])
                            .as_array()
                            .filter(|m| m.len() == 2)
                            .with_context(invalid)?;
                        let size = metrics[0].as_integer().with_context(invalid)?;
                        let line = metrics[1].as_integer().with_context(invalid)?;
                        let weight = style
                            .get("weight")
                            .unwrap_or(&base["weight"])
                            .as_integer()
                            .with_context(invalid)?;
                        ensure!(
                            (1..=128).contains(&size)
                                && (size..=256).contains(&line)
                                && (100..=900).contains(&weight),
                            "{}",
                            invalid()
                        );
                        next.text.insert(
                            role.clone(),
                            (px(size as f32), px(line as f32), FontWeight(weight as f32)),
                        );
                    }
                }
                // Accept the complete bundled spec without silently ignoring changed layout values.
                _ => ensure!(
                    value == &SPEC[section.as_str()],
                    "{section} requires a rebuild"
                ),
            }
        }
        ensure!(has_override, "no live design tokens in file");
        Ok(next)
    }
}

/// Require two equal reads before applying an edit or deletion. Writers should
/// still rename files atomically, since a partial TOML document can be valid.
pub struct Watcher {
    path: PathBuf,
    previous: Option<Vec<u8>>,
    settled: bool,
}

impl Watcher {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            previous: None,
            settled: true,
        }
    }

    pub fn poll(&mut self) -> Result<Option<Snapshot>> {
        const LIMIT: u64 = 128 * 1024;
        let bytes = match File::open(&self.path) {
            Ok(file) => {
                ensure!(file.metadata()?.is_file(), "expected a regular token file");
                let mut bytes = Vec::new();
                file.take(LIMIT + 1).read_to_end(&mut bytes)?;
                Some(bytes)
            }
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.into()),
        };
        if bytes != self.previous {
            self.previous = bytes;
            self.settled = false;
            return Ok(None);
        }
        if self.settled {
            return Ok(None);
        }
        self.settled = true;
        match &self.previous {
            None => Ok(Some(Snapshot::default())),
            Some(bytes) => {
                ensure!(bytes.len() <= LIMIT as usize, "token file exceeds 128 KiB");
                Snapshot::parse(bytes).map(Some)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::Path};

    #[test]
    fn bundled_file_and_partial_overrides_share_a_schema() -> Result<()> {
        let full = Snapshot::parse(include_bytes!("../../../../ui/assets/design/tokens.toml"))?;
        assert_eq!(
            full.dark.len(),
            SPEC["theme"]["dark"].as_table().unwrap().len()
        );
        assert_eq!(
            full.light.len(),
            SPEC["theme"]["light"].as_table().unwrap().len()
        );

        let input = br##"
            [theme.dark]
            accent = "#121314"
            [theme.light]
            scrim = "#01020344"
            [space]
            s2 = 11
            [radius]
            control = 7
            [typography.body]
            metrics = [18, 25]
            [typography.action]
            weight = 800
        "##;
        Snapshot::parse(input)?.install();
        let dark = Appearance::Dark.default_palette();
        let light = Appearance::Light.default_palette();
        assert_eq!(
            palette(Appearance::Dark, dark).accent,
            Hsla::from(rgb(0x121314))
        );
        assert_eq!(palette(Appearance::Light, light).accent, light.accent);
        assert_eq!(
            palette(Appearance::Light, light).scrim,
            Hsla::from(rgba(0x01020344))
        );
        assert_eq!(control_radius(), px(7.));
        assert_eq!(geometry().spacing, [SPACE_S1, px(11.), SPACE_S3]);
        assert_eq!(TEXT_BODY.metrics().0, px(18.));
        assert_eq!(TEXT_BODY.metrics().1, px(25.));
        assert_eq!(TEXT_ACTION.metrics().2, FontWeight(800.));

        Snapshot::default().install();
        assert_eq!(TEXT_BODY.metrics().0, TEXT_BODY.size);
        assert_eq!(control_radius(), RADIUS_CONTROL);
        Ok(())
    }

    #[test]
    fn invalid_input_cannot_replace_part_of_a_theme() {
        for invalid in [
            "",
            "[theme.dark",
            "theme.light.accent = '#ff000011'",
            "theme.dark.shadow = '#abcdef'",
            "theme.dark.acent = '#112233'",
            "theme.light.text = '#+abcde'",
            "radius.panel = -1",
            "space.s2 = 9999999",
            "typography.body.metrics = [20, 12]",
            "typography.label.weight = 901",
            "typography.unknown.weight = 500",
            "android.field_stroke_dp = 1.5",
            "component_size.touch_hit = 48",
            "space.s4 = 36",
            "layout.compact.padding.compact = 's1'",
            "space.s1 = 6\nlayout.compact.main_padding = 's1'",
            "typography.body.family = 'mono'",
        ] {
            assert!(Snapshot::parse(invalid.as_bytes()).is_err(), "{invalid}");
        }
    }

    #[test]
    fn watcher_debounces_edits_retains_good_values_and_restores_defaults() -> Result<()> {
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let dir = tempfile::tempdir_in(target)?;
        let path = dir.path().join("tokens.toml");
        let mut watcher = Watcher::new(path.clone());
        assert!(watcher.poll()?.is_none());

        fs::write(&path, "radius.control = 5")?;
        assert!(watcher.poll()?.is_none());
        fs::write(&path, "radius.control = 9")?;
        assert!(watcher.poll()?.is_none());
        watcher.poll()?.unwrap().install();
        assert_eq!(control_radius(), px(9.));
        assert!(watcher.poll()?.is_none());

        fs::write(&path, "radius.control = 6\ntheme.dark.accent = 'bad'")?;
        assert!(watcher.poll()?.is_none());
        assert!(watcher.poll().is_err());
        assert!(watcher.poll()?.is_none());
        assert_eq!(control_radius(), px(9.));

        fs::write(&path, "space.s1 = 3")?;
        assert!(watcher.poll()?.is_none());
        watcher.poll()?.unwrap().install();
        assert_eq!(control_radius(), RADIUS_CONTROL);
        assert_eq!(geometry().spacing[0], px(3.));

        fs::remove_file(path)?;
        assert!(watcher.poll()?.is_none());
        watcher.poll()?.unwrap().install();
        assert_eq!(geometry().spacing[0], SPACE_S1);
        assert!(watcher.poll()?.is_none());
        Ok(())
    }
}
