//! Only offer a version menu when the project has another usable release.
use super::*;
use crate::desktop::widgets::menu;

fn version_name<'a>(name: &'a str, title: &str) -> &'a str {
    if name.rsplit_once('.').is_some_and(|(_, ext)| {
        ["jar", "zip", "mrpack"]
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    }) {
        return name;
    }
    let Some(rest) = name
        .strip_prefix(title)
        .filter(|s| s.starts_with(char::is_whitespace))
    else {
        return name;
    };
    let suffix = rest.trim_start();
    let number = suffix.strip_prefix(['v', 'V']).unwrap_or(suffix);
    let prefix = number.trim_start_matches(|c: char| c.is_ascii_digit());
    if prefix.len() < number.len()
        && (prefix.is_empty() || prefix.starts_with(['.', '-', '+', ' ']))
    {
        suffix
    } else {
        name
    }
}

pub(super) fn version_control(
    dialog: &ProjectDialog,
    picked: &Picked,
    line: &Line<'_>,
    lines: &[Line<'_>],
    title: &str,
    cx: &Context<ResourcesView>,
) -> AnyElement {
    let label = version_name(line.name, title);
    let full = line.name.to_owned();
    let choices = dialog.choices.get_or_init(|| {
        lines
            .iter()
            .filter(|line| line.usable)
            .map(|line| {
                let tag = line
                    .channel
                    .map(|tag| format!(" · {tag}"))
                    .unwrap_or_default();
                let games = span(file_games(line.games));
                let name = version_name(line.name, title);
                let label = format!("{name}{tag} · {} · {games}", day(line.date));
                Choice::new(line.id.to_string(), label)
            })
            .collect()
    });
    if choices.len() <= 1 && (line.usable || choices.is_empty()) {
        let number = label.strip_prefix(['v', 'V']).unwrap_or(label);
        let label = if number
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        {
            format!("{} {label}", tr!("版本"))
        } else {
            label.to_owned()
        };
        return TEXT_ACTION
            .label(div().min_w_0().max_w_full().truncate(), label)
            .font_weight(FontWeight::SEMIBOLD)
            .id("project-version")
            .tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
            .into_any_element();
    }

    let label = label.to_owned();
    let project = dialog.project.clone();
    menu::attach_choices(
        "resource-release",
        move |open| {
            let version = row()
                .w_full()
                .min_w_0()
                .gap(ui_length(SPACE_S2))
                .child(TEXT_ACTION.label(div().flex_1().min_w_0().truncate(), label))
                .child(menu::Arrow {
                    id: "project-version-arrow",
                    open,
                    size: ICON_SMALL,
                    scale: 1.,
                });
            Button::with_content("project-version", full, version).full_width()
        },
        tr!("版本"),
        choices.clone(),
        picked.id.clone(),
        cx.listener(move |view, id: &String, _, cx| {
            if view
                .detail
                .as_ref()
                .is_some_and(|d| !d.closing && d.project == project)
            {
                view.resources.release = Some(id.clone());
                cx.notify();
            }
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_remove_an_exact_title_before_a_version() {
        assert_eq!(version_name("竹林数据预览 1.0", "竹林数据预览"), "1.0");
        assert_eq!(
            version_name("Forest v2.1-beta + Fabric", "Forest"),
            "v2.1-beta + Fabric"
        );
        for name in [
            "Forest",
            "Forest-1.0.jar",
            "Forest 1.0.jar",
            "Forest 3D",
            "Forestry 2",
            "Forest Edition 2",
        ] {
            assert_eq!(version_name(name, "Forest"), name);
        }
    }
}
