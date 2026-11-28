use std::collections::HashSet;
use std::ffi::CStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{self, NonNull};
use std::slice;

use fontconfig_sys::constants::*;
use fontconfig_sys::{
    FcConfig, FcConfigDestroy, FcConfigGetFonts, FcInitLoadConfigAndFonts, FcPattern,
    FcPatternGetBool, FcPatternGetDouble, FcPatternGetInteger, FcPatternGetString, FcResultMatch,
    FcSetSystem,
};
use fontdb::{Database, FaceInfo, Language, Source, Stretch, Style, Weight, ID};

// Fontconfig exports this in the same library as the functions in fontconfig_sys.
extern "C" {
    fn FcWeightToOpenTypeDouble(weight: f64) -> f64;
}

pub(super) fn load_system_fonts(db: &mut Database) -> bool {
    let Some(config) = Config::load() else {
        return false;
    };

    let mut seen = HashSet::new();
    for &pattern in config.fonts() {
        let Some(pattern) = NonNull::new(pattern) else {
            continue;
        };
        // The catalog owns the pattern for the duration of this loop.
        let Some(face) = Pattern(pattern).face_info() else {
            continue;
        };
        let Source::File(path) = &face.source else {
            continue;
        };
        if seen.insert((path.clone(), face.index)) {
            db.push_face_info(face);
        }
    }
    !seen.is_empty()
}

struct Config(NonNull<FcConfig>);

impl Config {
    fn load() -> Option<Self> {
        // This returns a private configuration with one owned reference.
        NonNull::new(unsafe { FcInitLoadConfigAndFonts() }).map(Self)
    }

    fn fonts(&self) -> &[*mut FcPattern] {
        // The font set and its array are borrowed from this configuration.
        let set = unsafe { FcConfigGetFonts(self.0.as_ptr(), FcSetSystem).as_ref() };
        match set {
            Some(set) if set.nfont > 0 && !set.fonts.is_null() => unsafe {
                slice::from_raw_parts(set.fonts, set.nfont as usize)
            },
            _ => &[],
        }
    }
}

impl Drop for Config {
    fn drop(&mut self) {
        unsafe { FcConfigDestroy(self.0.as_ptr()) }
    }
}

struct Pattern(NonNull<FcPattern>);

impl Pattern {
    fn face_info(&self) -> Option<FaceInfo> {
        // High index bits encode a named variation. The shaper uses the base face
        // and applies the requested weight itself. The variable range pattern
        // duplicates that face with range values in place of the default values.
        let index = u16::try_from(self.integer(FC_INDEX)?).ok()?;
        if self.is_variable_range() {
            return None;
        }

        let filename = self.string(FC_FILE, 0)?;
        let path = Path::new(std::ffi::OsStr::from_bytes(filename.to_bytes()));
        let extension = path.extension()?.to_str()?;
        if !["ttf", "ttc", "otf", "otc"]
            .iter()
            .any(|format| extension.eq_ignore_ascii_case(format))
        {
            return None;
        }

        let mut families = Vec::new();
        for index in 0.. {
            let Some(family) = self.string(FC_FAMILY, index) else {
                break;
            };
            let language = match self.string(FC_FAMILYLANG, index) {
                Some(tag) if [c"en", c"en-us"].contains(&tag) => Language::English_UnitedStates,
                _ => Language::Unknown,
            };
            families.push((family.to_string_lossy().into_owned(), language));
        }
        if families.is_empty() {
            return None;
        }
        if let Some(index) = families
            .iter()
            .position(|(_, lang)| *lang == Language::English_UnitedStates)
        {
            families.swap(0, index);
        }

        let style = match self.integer(FC_SLANT) {
            Some(FC_SLANT_ITALIC) => Style::Italic,
            Some(FC_SLANT_OBLIQUE) => Style::Oblique,
            _ => Style::Normal,
        };
        let weight = self
            .number(FC_WEIGHT)
            .map(|weight| unsafe { FcWeightToOpenTypeDouble(weight) })
            .filter(|weight| (1.0..=1000.0).contains(weight))
            .map_or(Weight::NORMAL, |weight| Weight(weight.round() as u16));
        let stretch = self.integer(FC_WIDTH).map_or(Stretch::Normal, font_stretch);

        Some(FaceInfo {
            id: ID::dummy(),
            source: Source::File(path.to_owned()),
            index: u32::from(index),
            families,
            post_script_name: self
                .string(FC_POSTSCRIPT_NAME, 0)?
                .to_string_lossy()
                .into_owned(),
            style,
            weight,
            stretch,
            monospaced: self
                .integer(FC_SPACING)
                .is_some_and(|spacing| spacing >= FC_MONO),
        })
    }

    fn string(&self, key: &CStr, index: i32) -> Option<&CStr> {
        let mut value = ptr::null_mut();
        let result =
            unsafe { FcPatternGetString(self.0.as_ptr(), key.as_ptr(), index, &mut value) };
        if result != FcResultMatch || value.is_null() {
            return None;
        }
        // The string borrows from the pattern and stays valid while it is alive.
        Some(unsafe { CStr::from_ptr(value.cast()) })
    }

    fn integer(&self, key: &CStr) -> Option<i32> {
        let mut value = 0;
        let result = unsafe { FcPatternGetInteger(self.0.as_ptr(), key.as_ptr(), 0, &mut value) };
        (result == FcResultMatch).then_some(value)
    }

    fn number(&self, key: &CStr) -> Option<f64> {
        let mut value = 0.0;
        let result = unsafe { FcPatternGetDouble(self.0.as_ptr(), key.as_ptr(), 0, &mut value) };
        (result == FcResultMatch).then_some(value)
    }

    fn is_variable_range(&self) -> bool {
        let mut value = 0;
        let result =
            unsafe { FcPatternGetBool(self.0.as_ptr(), FC_VARIABLE.as_ptr(), 0, &mut value) };
        result == FcResultMatch && value != 0
    }
}

fn font_stretch(width: i32) -> Stretch {
    [
        (FC_WIDTH_ULTRACONDENSED, Stretch::UltraCondensed),
        (FC_WIDTH_EXTRACONDENSED, Stretch::ExtraCondensed),
        (FC_WIDTH_CONDENSED, Stretch::Condensed),
        (FC_WIDTH_SEMICONDENSED, Stretch::SemiCondensed),
        (FC_WIDTH_NORMAL, Stretch::Normal),
        (FC_WIDTH_SEMIEXPANDED, Stretch::SemiExpanded),
        (FC_WIDTH_EXPANDED, Stretch::Expanded),
        (FC_WIDTH_EXTRAEXPANDED, Stretch::ExtraExpanded),
        (FC_WIDTH_ULTRAEXPANDED, Stretch::UltraExpanded),
    ]
    .into_iter()
    .min_by_key(|(value, _)| width.abs_diff(*value))
    .map_or(Stretch::Normal, |(_, stretch)| stretch)
}
