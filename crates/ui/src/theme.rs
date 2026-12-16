//! The app's look: one deliberate dark palette (colors and syntax highlighting live
//! in `assets/theme.json`) plus type and radius settings.
use gpui_kit::component::theme::ThemeRegistry;
use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;
use std::rc::Rc;

const THEME_JSON: &str = include_str!("../assets/theme.json");
const THEME_NAME: &str = "Claude IDE Dark";
const LIGHT_THEME_NAME: &str = "Claude IDE Light";

pub fn install(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    let config = {
        let registry = ThemeRegistry::global_mut(cx);
        match registry.load_themes_from_str(THEME_JSON) {
            Ok(()) => registry.themes().get(THEME_NAME).cloned(),
            Err(e) => {
                eprintln!("could not load the app theme, using the default: {e}");
                None
            }
        }
    };
    if let Some(config) = config {
        Theme::global_mut(cx).apply_config(&Rc::new((*config).clone()));
    }
    let theme = Theme::global_mut(cx);
    theme.font_size = px(14.);
    theme.mono_font_size = px(13.);
    theme.radius = px(8.);
    theme.radius_lg = px(12.);
    theme.shadow = false;
}

/// Applies the app's own theme again (after another theme was active): the light one when
/// `light`, else the dark one.
pub fn apply_default(cx: &mut App, ui_font: f32, light: bool) {
    let name = if light { LIGHT_THEME_NAME } else { THEME_NAME };
    let config = ThemeRegistry::global(cx).themes().get(name).cloned();
    if let Some(config) = config {
        Theme::global_mut(cx).apply_config(&Rc::new((*config).clone()));
    }
    set_metrics(cx, ui_font);
}

/// Loads a theme file from an extension and applies the theme called `name` in it. Names
/// are prefixed with the extension id so they cannot replace the app's own theme.
pub fn apply_extension_theme(
    cx: &mut App,
    ext_id: &str,
    json: &str,
    name: &str,
    ui_font: f32,
) -> Result<(), String> {
    let namespaced = namespace_themes(json, ext_id)?;
    let full = format!("{ext_id}/{name}");
    let config = {
        let registry = ThemeRegistry::global_mut(cx);
        registry
            .load_themes_from_str(&namespaced)
            .map_err(|e| format!("could not load the theme: {e}"))?;
        registry.themes().get(full.as_str()).cloned()
    };
    let config = config.ok_or_else(|| format!("theme “{name}” was not found in its file"))?;
    Theme::global_mut(cx).apply_config(&Rc::new((*config).clone()));
    set_metrics(cx, ui_font);
    Ok(())
}

/// Prefixes every theme name in a theme file with `<ext_id>/`.
pub fn namespace_themes(json: &str, ext_id: &str) -> Result<String, String> {
    let mut v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(themes) = v.get_mut("themes").and_then(|t| t.as_array_mut()) {
        for t in themes {
            if let Some(n) = t.get("name").and_then(|n| n.as_str()).map(str::to_owned) {
                t["name"] = serde_json::Value::String(format!("{ext_id}/{n}"));
            }
        }
    }
    serde_json::to_string(&v).map_err(|e| e.to_string())
}

/// Sizes and shapes belong to the app, not to a theme.
fn set_metrics(cx: &mut App, ui_font: f32) {
    let theme = Theme::global_mut(cx);
    theme.font_size = px(ui_font);
    theme.mono_font_size = px(13.);
    theme.radius = px(8.);
    theme.radius_lg = px(12.);
    theme.shadow = false;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn light_and_dark_define_the_same_things() {
        let v: serde_json::Value = serde_json::from_str(THEME_JSON).unwrap();
        let themes = v["themes"].as_array().unwrap();
        let find = |name: &str| themes.iter().find(|t| t["name"] == name).unwrap();
        let (dark, light) = (find(THEME_NAME), find(LIGHT_THEME_NAME));
        assert_eq!(dark["mode"], "dark");
        assert_eq!(light["mode"], "light");
        let keys = |t: &serde_json::Value, part: &str| -> Vec<String> {
            t[part].as_object().unwrap().keys().cloned().collect()
        };
        assert_eq!(keys(dark, "colors"), keys(light, "colors"));
        assert_eq!(
            keys(&dark["highlight"], "syntax"),
            keys(&light["highlight"], "syntax")
        );
    }

    #[core::prelude::v1::test]
    fn theme_names_get_the_extension_prefix() {
        let out = namespace_themes(
            r#"{"themes":[{"name":"Ocean","mode":"dark","colors":{}}]}"#,
            "acme.ocean",
        )
        .unwrap();
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["themes"][0]["name"], "acme.ocean/Ocean");
        assert!(namespace_themes("nope", "a.b").is_err());
    }
}
