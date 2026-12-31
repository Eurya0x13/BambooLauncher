//! FPS-style Android touch control profiles, presets, and persistence.
use std::{fs, io::ErrorKind, path::Path};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;
pub const MAX_PROFILES: usize = 8;
pub const MAX_WIDGETS: usize = 48;

pub const BINDING_NONE: i32 = 0;
pub const BINDING_MOUSE_LEFT: i32 = -1;
pub const BINDING_MOUSE_RIGHT: i32 = -2;
pub const BINDING_MOUSE_MIDDLE: i32 = -3;

pub const KEY_SPACE: i32 = 32;
pub const KEY_ESCAPE: i32 = 256;
pub const KEY_ENTER: i32 = 257;
pub const KEY_TAB: i32 = 258;
pub const KEY_BACKSPACE: i32 = 259;
pub const KEY_F1: i32 = 290;
pub const KEY_F3: i32 = 292;
pub const KEY_F5: i32 = 294;
pub const KEY_LEFT_SHIFT: i32 = 340;
pub const KEY_LEFT_CONTROL: i32 = 341;
pub const KEY_LEFT_ALT: i32 = 342;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PresetKind {
    #[default]
    TwoFinger,
    FourFinger,
    ClassicDpad,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LookAccelMode {
    #[default]
    Fixed,
    Distance,
    Speed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    #[default]
    Button,
    Joystick,
    Dpad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WidgetVisibility {
    #[default]
    InGame,
    Menu,
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WidgetAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    #[default]
    BottomLeft,
    BottomCenter,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WidgetShape {
    #[default]
    Rounded,
    Circle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    #[default]
    Hold,
    #[serde(rename = "down")]
    TapDown,
    #[serde(rename = "up")]
    TapUp,
    Toggle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchLookSettings {
    pub sensitivity_x: f32,
    pub sensitivity_y: f32,
    pub accel_mode: LookAccelMode,
    pub invert_y: bool,
    pub slop_dp: f32,
    pub left_zone_blocks_look: bool,
    pub camera_handoff: bool,
    pub edge_guard_dp: f32,
    pub menu_assist_enabled: bool,
}

impl Default for TouchLookSettings {
    fn default() -> Self {
        Self {
            sensitivity_x: 1.0,
            sensitivity_y: 1.0,
            accel_mode: LookAccelMode::Fixed,
            invert_y: false,
            slop_dp: 2.0,
            left_zone_blocks_look: true,
            camera_handoff: true,
            edge_guard_dp: 8.0,
            menu_assist_enabled: true,
        }
    }
}

impl TouchLookSettings {
    pub fn clamp(&mut self) {
        self.sensitivity_x = finite_or(self.sensitivity_x, 1.0).clamp(0.2, 3.0);
        self.sensitivity_y = finite_or(self.sensitivity_y, 1.0).clamp(0.2, 3.0);
        self.slop_dp = finite_or(self.slop_dp, 2.0).clamp(0.0, 8.0);
        self.edge_guard_dp = finite_or(self.edge_guard_dp, 8.0).clamp(0.0, 24.0);
    }
}

/// Stable profile identifiers. Only the UI maps these to bundled artwork.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetIcon {
    Up,
    Left,
    Down,
    Right,
    Jump,
    Sneak,
    Sprint,
    Inventory,
    Mine,
    Place,
    Attack,
    Shield,
    Bow,
    Aim,
    Perspective,
    Chat,
}

impl WidgetIcon {
    // A newer profile can name an icon this version doesn't ship. Preserve the
    // label and the rest of the layout even if this optional value is malformed.
    fn read<'de, D: serde::Deserializer<'de>>(source: D) -> Result<Option<Self>, D::Error> {
        let value = serde_json::Value::deserialize(source)?;
        Ok(if value.is_string() {
            Self::deserialize(value).ok()
        } else {
            None
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchWidget {
    pub id: String,
    pub kind: WidgetKind,
    pub visibility: WidgetVisibility,
    pub anchor: WidgetAnchor,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub hitbox_pad: f32,
    pub opacity: f32,
    pub shape: WidgetShape,
    pub label: String,
    // The old preset fingerprints are hashes of serialized widget lists.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "WidgetIcon::read"
    )]
    pub icon: Option<WidgetIcon>,
    pub description: String,
    pub binding: i32,
    pub trigger: TriggerMode,
    pub drag_look: bool,
    pub swipe_through: bool,
    pub floating: bool,
    pub sprint_lock: bool,
    pub deadzone: f32,
    pub sprint_binding: i32,
}

impl Default for TouchWidget {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: WidgetKind::Button,
            visibility: WidgetVisibility::InGame,
            anchor: WidgetAnchor::BottomRight,
            x: 24.0,
            y: 24.0,
            width: 52.0,
            height: 52.0,
            hitbox_pad: 6.0,
            opacity: 0.78,
            shape: WidgetShape::Rounded,
            label: String::new(),
            icon: None,
            description: String::new(),
            binding: BINDING_NONE,
            trigger: TriggerMode::Hold,
            drag_look: false,
            swipe_through: false,
            floating: false,
            sprint_lock: false,
            deadzone: 0.18,
            sprint_binding: KEY_LEFT_CONTROL,
        }
    }
}

impl TouchWidget {
    pub fn clamp(&mut self) {
        self.x = finite_or(self.x, 0.0).clamp(-400.0, 1600.0);
        self.y = finite_or(self.y, 0.0).clamp(-400.0, 1000.0);
        let min_size = match self.kind {
            WidgetKind::Joystick => 84.0,
            WidgetKind::Button | WidgetKind::Dpad => 32.0,
        };
        let max_size = match self.kind {
            WidgetKind::Joystick => 220.0,
            WidgetKind::Button | WidgetKind::Dpad => 160.0,
        };
        self.width = finite_or(self.width, min_size).clamp(min_size, max_size);
        self.height = finite_or(self.height, min_size).clamp(min_size, max_size);
        self.hitbox_pad = finite_or(self.hitbox_pad, 6.0).clamp(0.0, 24.0);
        self.opacity = finite_or(self.opacity, 0.78).clamp(0.15, 1.0);
        self.deadzone = finite_or(self.deadzone, 0.18).clamp(0.08, 0.45);

        if self.kind == WidgetKind::Joystick {
            self.icon = None;
        }
        if self.label.len() > 64 {
            self.label = self.label.chars().take(24).collect();
        }

        if self.description.len() > 160 {
            self.description = self.description.chars().take(64).collect();
        }
    }
}

/// Host-owned HUD entry. Only its position is user-editable.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SettingsButtonPosition {
    pub anchor: WidgetAnchor,
    pub x: f32,
    pub y: f32,
}

/// The keyboard command is owned by the host. Layouts can only style and position it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct InputButtonStyle {
    pub anchor: WidgetAnchor,
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub opacity: f32,
    pub shape: WidgetShape,
}

impl Default for InputButtonStyle {
    fn default() -> Self {
        Self {
            anchor: WidgetAnchor::TopRight,
            x: 60.0,
            y: 8.0,
            size: 40.0,
            opacity: 0.85,
            shape: WidgetShape::Circle,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchProfile {
    pub id: String,
    pub name: String,
    pub preset: PresetKind,
    pub look: TouchLookSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings_button: Option<SettingsButtonPosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_button: Option<InputButtonStyle>,
    pub widgets: Vec<TouchWidget>,
}

impl Default for TouchProfile {
    fn default() -> Self {
        preset_profile(PresetKind::TwoFinger, true)
    }
}

impl TouchProfile {
    pub fn sanitize(&mut self) {
        self.look.clamp();

        if let Some(position) = &mut self.settings_button {
            position.x = finite_or(position.x, 12.0).clamp(-400.0, 1600.0);
            position.y = finite_or(position.y, 8.0).clamp(-400.0, 1000.0);
        }

        if let Some(style) = &mut self.input_button {
            style.x = finite_or(style.x, 60.0).clamp(-400.0, 1600.0);
            style.y = finite_or(style.y, 8.0).clamp(-400.0, 1000.0);
            style.size = finite_or(style.size, 40.0).clamp(32.0, 80.0);
            style.opacity = finite_or(style.opacity, 0.85).clamp(0.15, 1.0);
        }

        self.widgets.truncate(MAX_WIDGETS);

        for (index, widget) in self.widgets.iter_mut().enumerate() {
            if widget.id.trim().is_empty() {
                widget.id = format!("widget-{}", index + 1);
            }

            widget.clamp();
        }
    }

    pub fn joystick_mut(&mut self) -> Option<&mut TouchWidget> {
        self.widgets
            .iter_mut()
            .find(|widget| widget.kind == WidgetKind::Joystick)
    }

    pub fn joystick(&self) -> Option<&TouchWidget> {
        self.widgets
            .iter()
            .find(|widget| widget.kind == WidgetKind::Joystick)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TouchControlsStore {
    pub version: u32,
    pub active_profile_id: String,
    pub profiles: Vec<TouchProfile>,
}

impl Default for TouchControlsStore {
    fn default() -> Self {
        Self::default_for_language("zh-CN")
    }
}

impl TouchControlsStore {
    pub fn default_for_language(language: &str) -> Self {
        let zh = language.starts_with("zh");
        let two_finger = preset_profile(PresetKind::TwoFinger, zh);
        let four_finger = preset_profile(PresetKind::FourFinger, zh);
        let classic_dpad = preset_profile(PresetKind::ClassicDpad, zh);

        Self {
            version: SCHEMA_VERSION,
            active_profile_id: two_finger.id.clone(),
            profiles: vec![two_finger, four_finger, classic_dpad],
        }
    }

    pub fn sanitize(&mut self, language: &str) {
        self.version = SCHEMA_VERSION;
        self.profiles.truncate(MAX_PROFILES);

        if self.profiles.is_empty() {
            *self = Self::default_for_language(language);
            return;
        }

        for (index, profile) in self.profiles.iter_mut().enumerate() {
            if profile.id.trim().is_empty() {
                profile.id = format!("profile-{}", index + 1);
            }

            if profile.name.trim().is_empty() {
                profile.name = format!("Profile {}", index + 1);
            }

            profile.sanitize();
        }

        if !self
            .profiles
            .iter()
            .any(|profile| profile.id == self.active_profile_id)
        {
            self.active_profile_id = self.profiles[0].id.clone();
        }
    }

    pub fn active(&self) -> &TouchProfile {
        self.profiles
            .iter()
            .find(|profile| profile.id == self.active_profile_id)
            .unwrap_or(&self.profiles[0])
    }

    pub fn active_mut(&mut self) -> &mut TouchProfile {
        let index = self
            .profiles
            .iter()
            .position(|profile| profile.id == self.active_profile_id)
            .unwrap_or(0);
        &mut self.profiles[index]
    }

    pub fn select_preset(&mut self, preset: PresetKind, language: &str) {
        if let Some(existing) = self
            .profiles
            .iter()
            .find(|profile| profile.preset == preset)
        {
            self.active_profile_id = existing.id.clone();
            return;
        }

        let zh = language.starts_with("zh");
        let fresh = preset_profile(preset, zh);
        let id = fresh.id.clone();

        if self.profiles.len() >= MAX_PROFILES {
            return;
        }

        self.profiles.push(fresh);
        self.active_profile_id = id;
    }

    pub fn reset_active_to_preset(&mut self, language: &str) {
        let zh = language.starts_with("zh");
        let active = self.active_mut();
        let id = active.id.clone();
        let name = active.name.clone();
        let preset = match active.preset {
            PresetKind::Custom => PresetKind::TwoFinger,
            other => other,
        };
        let mut fresh = preset_profile(preset, zh);

        fresh.id = id;
        fresh.name = name;
        *active = fresh;
    }

    pub fn can_delete_active(&self) -> bool {
        self.profiles.len() > 1
            && !matches!(
                self.active().id.as_str(),
                "two-finger" | "four-finger" | "classic-dpad"
            )
    }

    pub fn delete_active(&mut self, expected_id: &str) -> Result<()> {
        ensure!(
            self.can_delete_active() && self.active().id == expected_id,
            "无法删除该布局方案"
        );
        let index = self
            .profiles
            .iter()
            .position(|p| p.id == expected_id)
            .context("布局方案不存在")?;
        self.profiles.remove(index);
        self.active_profile_id = self.profiles[index.min(self.profiles.len() - 1)].id.clone();

        Ok(())
    }

    pub fn duplicate_active(&mut self, language: &str) -> Result<String> {
        ensure!(self.profiles.len() < MAX_PROFILES, "已达到布局方案数量上限");
        let zh = language.starts_with("zh");
        let mut copy = self.active().clone();

        // A deleted profile may still be referenced by an instance.
        copy.id = format!("custom-{}", uuid::Uuid::new_v4());
        copy.name = (self.profiles.len() + 1..)
            .map(|suffix| {
                if zh {
                    format!("自定义方案 {suffix}")
                } else {
                    format!("Custom {suffix}")
                }
            })
            .find(|name| self.profiles.iter().all(|item| item.name != *name))
            .expect("a bounded profile list cannot exhaust names");
        copy.preset = PresetKind::Custom;
        let id = copy.id.clone();
        self.profiles.push(copy);
        self.active_profile_id = id.clone();

        Ok(id)
    }

    pub fn import_profile_json(&mut self, json: &str, language: &str) -> Result<String> {
        let mut profile: TouchProfile = serde_json::from_str(json).context("布局 JSON 格式无效")?;
        profile.sanitize();
        ensure!(!profile.widgets.is_empty(), "布局中至少需要一个控件");
        ensure!(self.profiles.len() < MAX_PROFILES, "已达到布局方案数量上限");

        if profile.id.trim().is_empty() || self.profiles.iter().any(|p| p.id == profile.id) {
            profile.id = (1..)
                .map(|suffix| format!("import-{suffix}"))
                .find(|id| self.profiles.iter().all(|p| p.id != *id))
                .expect("a bounded profile list cannot exhaust IDs");
        }

        let id = profile.id.clone();
        self.profiles.push(profile);
        self.active_profile_id = id.clone();
        self.sanitize(language);

        Ok(id)
    }

    pub fn export_active_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self.active())?)
    }
}

pub fn load_store(path: Option<&Path>, language: &str) -> TouchControlsStore {
    let Some(path) = path else {
        return TouchControlsStore::default_for_language(language);
    };

    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<TouchControlsStore>(&text) {
            Ok(store) => prepare_store(store, language),
            Err(error) => {
                eprintln!(
                    "Invalid touch-controls.json at {}, falling back to defaults: {error}",
                    path.display()
                );
                TouchControlsStore::default_for_language(language)
            }
        },
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let mut store = TouchControlsStore::default_for_language(language);
            let legacy_path = path.with_file_name("touch-layout.lua");

            if legacy_path.is_file() {
                let widgets = crate::touch_layout::load(Some(&legacy_path), language)
                    .and_then(|json| Ok(serde_json::from_str::<Vec<TouchWidget>>(&json)?));

                match widgets {
                    Ok(widgets) => {
                        let mut profile = TouchProfile {
                            id: "legacy-layout".into(),
                            name: if language.starts_with("zh") {
                                "原有布局"
                            } else {
                                "Previous Layout"
                            }
                            .into(),
                            preset: PresetKind::Custom,
                            settings_button: None,
                            input_button: None,
                            look: TouchLookSettings {
                                left_zone_blocks_look: false,
                                menu_assist_enabled: false,
                                ..TouchLookSettings::default()
                            },
                            widgets,
                        };

                        profile.sanitize();
                        store.active_profile_id.clone_from(&profile.id);
                        store.profiles.push(profile);
                    }
                    Err(error) => eprintln!("Unable to import touch-layout.lua: {error:#}"),
                }
            }

            store
        }
        Err(error) => {
            eprintln!(
                "Unable to read touch-controls.json at {}: {error}",
                path.display()
            );
            TouchControlsStore::default_for_language(language)
        }
    }
}

fn prepare_store(mut store: TouchControlsStore, language: &str) -> TouchControlsStore {
    store.sanitize(language);
    for profile in &mut store.profiles {
        presets::upgrade_defaults(profile, language.starts_with("zh"));
    }
    store
}

mod persistence;

pub use persistence::{
    SensitivityAxis, load_editor_store, save_sensitivity, save_store, save_store_if_unchanged,
};

/// Produce the JSON payload consumed by Android `GameActivity` (`ControlProfile.parse`).
pub fn layout_for_instance(
    controls_path: Option<&Path>,
    language: &str,
    selected: Option<&str>,
) -> Result<String> {
    let store = load_store(controls_path, language);
    let profile = store
        .profiles
        .iter()
        .find(|p| Some(p.id.as_str()) == selected)
        .unwrap_or_else(|| store.active());
    Ok(serde_json::to_string(profile)?)
}

mod presets;

pub use presets::preset_profile;

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn keyboard_style_is_independent_of_bindings_and_legacy_profiles() {
        let mut store = TouchControlsStore::default_for_language("en-US");
        assert!(store.active().input_button.is_none());
        let count = store.active().widgets.len();
        let mut raw = serde_json::to_value(store.active()).unwrap();
        raw["input_button"] = serde_json::json!({"size": 91, "opacity": 0.54,
            "shape": "rounded", "x": 72, "visibility": "menu", "binding": 256});
        *store.active_mut() = serde_json::from_value(raw).unwrap();
        store.sanitize("en-US");
        let exported: serde_json::Value =
            serde_json::from_str(&store.export_active_json().unwrap()).unwrap();
        let button = &exported["input_button"];
        assert_eq!(button["anchor"], "top_right");
        assert_eq!(button["size"], 80.0);
        assert_eq!(button["shape"], "rounded");
        assert!(button.get("binding").is_none() && button.get("visibility").is_none());
        assert_eq!(store.active().widgets.len(), count);
    }

    #[test]
    fn settings_button_position_survives_launch_without_using_a_widget_slot() {
        let mut store = TouchControlsStore::default_for_language("en-US");
        let original = store.active().widgets.len();
        let position = SettingsButtonPosition {
            anchor: WidgetAnchor::TopLeft,
            x: 32.0,
            y: 16.0,
        };

        assert!(store.active().settings_button.is_none());
        store.active_mut().settings_button = Some(position);
        store.sanitize("en-US");
        let profile: TouchProfile =
            serde_json::from_str(&store.export_active_json().unwrap()).unwrap();
        assert_eq!(profile.settings_button, Some(position));
        assert_eq!(profile.widgets.len(), original);
    }

    #[test]
    fn default_store_has_three_valid_presets() {
        let store = TouchControlsStore::default_for_language("zh-CN");
        assert_eq!(store.profiles.len(), 3);
        assert_eq!(store.active().id, "two-finger");
        assert!(store.active().joystick().is_some());
        assert!(
            store
                .active()
                .widgets
                .iter()
                .any(|w| w.visibility == WidgetVisibility::Menu)
        );
        assert!(
            store
                .active()
                .widgets
                .iter()
                .any(|w| w.binding == BINDING_MOUSE_LEFT && w.drag_look)
        );
    }

    #[test]
    fn sanitize_clamps_out_of_bounds_values() {
        let mut store = TouchControlsStore::default_for_language("en-US");
        store.active_mut().look.sensitivity_x = 99.0;
        store.active_mut().look.sensitivity_y = f32::NAN;
        store.active_mut().look.edge_guard_dp = -5.0;
        store.active_mut().widgets[0].opacity = 0.01;
        store.active_mut().widgets[0].width = 5.0;
        store.sanitize("en-US");

        assert_eq!(store.active().look.sensitivity_x, 3.0);
        assert_eq!(store.active().look.sensitivity_y, 1.0);
        assert_eq!(store.active().look.edge_guard_dp, 0.0);
        assert_eq!(store.active().widgets[0].opacity, 0.15);
        assert!(store.active().widgets[0].width >= 84.0);
    }

    #[test]
    fn launch_prefers_saved_geometry_over_legacy_layout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("touch-controls.json");
        fs::write(
            dir.path().join("touch-layout.lua"),
            include_str!("../../../android/controls/default.lua"),
        )
        .unwrap();

        let mut store = load_store(Some(&path), "en-US");
        assert_eq!(store.active().preset, PresetKind::Custom);
        assert_eq!(store.active().id, "legacy-layout");
        store.active_mut().widgets[0].x = 96.0;
        save_store(&path, &store).unwrap();
        store.active_mut().widgets[0].x = 112.0;
        save_store(&path, &store).unwrap();

        let launch: TouchProfile =
            serde_json::from_str(&layout_for_instance(Some(&path), "en-US", None).unwrap())
                .unwrap();
        assert_eq!(launch.widgets[0].x, 112.0);
        assert!(dir.path().join("touch-layout.lua").is_file());
    }

    #[test]
    fn instance_selection_does_not_overwrite_the_active_layout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("controls.json");
        let store = TouchControlsStore::default_for_language("en-US");

        save_store(&path, &store).unwrap();
        let read = |id: &str| -> TouchProfile {
            serde_json::from_str(&layout_for_instance(Some(&path), "en-US", Some(id)).unwrap())
                .unwrap()
        };
        let other = &store.profiles[1].id;
        assert_eq!(&read(other).id, other);
        assert_eq!(read("missing").id, store.active_profile_id);
        assert_eq!(
            load_store(Some(&path), "en-US").active_profile_id,
            store.active_profile_id
        );
    }

    #[test]
    fn deletion_protects_presets_and_keeps_new_copies_distinct() {
        let mut store = TouchControlsStore::default();
        for profile in store.profiles.clone() {
            store.active_profile_id = profile.id.clone();
            assert!(store.delete_active(&profile.id).is_err());
        }

        let first = store.duplicate_active("zh-CN").unwrap();
        let second = store.duplicate_active("zh-CN").unwrap();
        assert!(store.delete_active(&first).is_err());
        store.active_profile_id = first.clone();
        store.delete_active(&first).unwrap();
        assert_eq!(store.active().id, second);
        let name = store.active().name.clone();
        let third = store.duplicate_active("zh-CN").unwrap();
        assert_ne!(store.active().name, name);
        assert_ne!(third, first);
        assert_ne!(third, second);
        store.delete_active(&third).unwrap();
        assert_eq!(store.active().id, second);
        store.profiles.retain(|item| item.id == second);
        assert!(store.delete_active(&second).is_err());
    }

    #[test]
    fn save_load_and_import_export_roundtrip() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("bamboo-touch-test-{unique}"));
        let path = dir.join("touch-controls.json");

        let mut store = TouchControlsStore::default_for_language("zh-CN");

        store.select_preset(PresetKind::FourFinger, "zh-CN");
        store.active_mut().look.sensitivity_x = 1.45;
        store.active_mut().look.accel_mode = LookAccelMode::Speed;
        save_store(&path, &store).unwrap();

        let loaded = load_store(Some(&path), "zh-CN");
        assert_eq!(loaded.active().id, "four-finger");
        assert!((loaded.active().look.sensitivity_x - 1.45).abs() < 1e-5);
        assert_eq!(loaded.active().look.accel_mode, LookAccelMode::Speed);

        let exported = loaded.export_active_json().unwrap();
        let mut imported = TouchControlsStore::default_for_language("zh-CN");
        let new_id = imported.import_profile_json(&exported, "zh-CN").unwrap();

        assert_eq!(imported.active().id, new_id);
        assert_eq!(imported.profiles.len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }
}
