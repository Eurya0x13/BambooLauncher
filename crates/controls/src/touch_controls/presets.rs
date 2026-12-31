//! The GPUI editor and the Android game host consume the same bundled profiles.
use super::{PresetKind, TouchLookSettings, TouchProfile, TouchWidget};
use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Template {
    #[serde(flatten)]
    control: TouchWidget,
    label_zh: String,
    description_zh: String,
}

#[derive(Deserialize)]
struct Presets {
    two_finger: Vec<Template>,
    four_finger: Vec<Template>,
    classic_dpad: Vec<Template>,
    menu: Vec<Template>,
}

static PRESETS: LazyLock<Presets> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../android/res/raw/control_presets.json"
    ))
    .expect("bundled control presets must follow the touch schema")
});

pub fn preset_profile(preset: PresetKind, zh: bool) -> TouchProfile {
    let (id, name, controls) = match preset {
        PresetKind::TwoFinger => (
            "two-finger",
            ["Two-Finger", "经典二指"],
            &PRESETS.two_finger,
        ),
        PresetKind::FourFinger => (
            "four-finger",
            ["Four-Finger Claw", "四指爪"],
            &PRESETS.four_finger,
        ),
        PresetKind::ClassicDpad => (
            "classic-dpad",
            ["Swipe D-Pad", "滑切十字键"],
            &PRESETS.classic_dpad,
        ),
        PresetKind::Custom => ("custom", ["Custom", "自定义方案"], &PRESETS.two_finger),
    };
    let widgets = controls
        .iter()
        .chain(&PRESETS.menu)
        .map(|item| {
            let mut widget = item.control.clone();
            if zh {
                widget.label.clone_from(&item.label_zh);
                widget.description.clone_from(&item.description_zh);
            }
            widget
        })
        .collect();
    TouchProfile {
        id: id.into(),
        name: name[usize::from(zh)].into(),
        preset,
        settings_button: None,
        input_button: None,
        look: TouchLookSettings::default(),
        widgets,
    }
}

/// 67fe39fe shipped unversioned presets. Only replace a complete, unchanged built-in
/// widget list. Compare both locales, independently of the current UI language.
/// Keep the user's name, camera settings, fixed buttons and active profile untouched.
pub(super) fn upgrade_defaults(profile: &mut TouchProfile, zh: bool) {
    use sha2::{Digest, Sha256};

    // Digests of serde_json::to_vec(&sanitized_preset.widgets), English then Chinese.
    let known = match (profile.id.as_str(), profile.preset) {
        ("two-finger", PresetKind::TwoFinger) => [
            "7deb5e75ecd8ab26672dba3dfb56822e6054b4ceb06f3a8abe2bba17b2c539b4",
            "0bba6c1d249e2be071ed9a188892c51dca7ec3f0c3e9511639fa48353e3da081",
        ],
        ("four-finger", PresetKind::FourFinger) => [
            "fcba43aec8652e4e085677b2f991037f9e8d80044f9898b43660050900d7a407",
            "9166ff167a164d4801a8fefd65eb2ac8ffc36b8dd6ca5aab5b90d89ba03c69bc",
        ],
        ("classic-dpad", PresetKind::ClassicDpad) => [
            "4dea486375b06927c0a1d7933063fbefe740a502d08a211b92b459318d16667e",
            "5d53657625fee8cf7501aac0ec1ba8b6a0d1bbf55dee37c1b072084aace6061d",
        ],
        _ => return,
    };
    let Ok(bytes) = serde_json::to_vec(&profile.widgets) else {
        return;
    };
    let identity = hex::encode(Sha256::digest(bytes));
    if known.contains(&identity.as_str()) {
        profile.widgets = preset_profile(profile.preset, zh).widgets;
    }
}

#[cfg(test)]
mod tests {
    use crate::editor::{Canvas, Editor, Layer};
    use crate::touch_controls::{
        BINDING_MOUSE_LEFT, BINDING_MOUSE_RIGHT, KEY_SPACE, TouchControlsStore, WidgetVisibility,
    };

    #[test]
    fn presets_keep_controls_separate_including_system_keys() {
        for lang in ["zh-CN", "en-US"] {
            let store = TouchControlsStore::default_for_language(lang);
            for profile in &store.profiles {
                let mut editor = Editor::new(store.clone(), lang);
                editor.select_profile(&profile.id);
                for key in [KEY_SPACE, BINDING_MOUSE_LEFT, BINDING_MOUSE_RIGHT] {
                    assert!(
                        profile
                            .widgets
                            .iter()
                            .any(|w| w.binding == key && w.visibility == WidgetVisibility::InGame)
                    );
                }
                for layer in [Layer::Game, Layer::Menu] {
                    editor.set_layer(layer);
                    for (w, h) in [(568., 288.), (800., 360.), (1024., 768.)] {
                        let canvas = Canvas::new(w, h, 1.);
                        let targets = editor.visible();
                        for (i, &target) in targets.iter().enumerate() {
                            let a = editor.bounds(target, canvas).unwrap();
                            for &other in &targets[..i] {
                                let b = editor.bounds(other, canvas).unwrap();
                                assert!(
                                    a.x + a.width <= b.x
                                        || b.x + b.width <= a.x
                                        || a.y + a.height <= b.y
                                        || b.y + b.height <= a.y,
                                    "{}: {target:?} overlaps {other:?}",
                                    profile.id
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
