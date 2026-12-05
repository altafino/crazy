//! Godot's config files (`project.godot`, `export_presets.cfg`): an INI-like format with
//! `[section]` headers and `key=value` lines whose values are Godot literals. Only quoted string
//! values are read and written here; every other line is kept byte for byte.

use std::path::Path;

pub(crate) const PROJECT_FILE: &str = "project.godot";
pub(crate) const PRESETS_FILE: &str = "export_presets.cfg";
/// Export preset names Studio builds with; the template has both, Claude is told to keep them.
pub(crate) const LINUX_PRESET: &str = "Linux";
pub(crate) const WINDOWS_PRESET: &str = "Windows Desktop";

/// What Studio needs from `project.godot`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct GodotConfig {
    pub name: Option<String>,
    pub version: Option<String>,
    pub main_scene: Option<String>,
}

pub(crate) fn read_project_godot(dir: &Path) -> Option<GodotConfig> {
    let text = std::fs::read_to_string(dir.join(PROJECT_FILE)).ok()?;
    Some(GodotConfig {
        name: get_cfg_value(&text, "application", "config/name"),
        version: get_cfg_value(&text, "application", "config/version"),
        main_scene: get_cfg_value(&text, "application", "run/main_scene"),
    })
}

/// The string value of `key` in `[section]`; None when absent or not a quoted string.
pub(crate) fn get_cfg_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current = "";
    for line in text.lines() {
        let t = line.trim();
        if let Some(name) = section_name(t) {
            current = name;
        } else if current == section
            && let Some((k, v)) = t.split_once('=')
            && k.trim() == key
        {
            return unquote(v.trim());
        }
    }
    None
}

/// Sets `key` in `[section]` to the string `value`, replacing the line or adding it at the end of
/// the section (and the section at the end of the file when missing).
pub(crate) fn set_cfg_value(text: &str, section: &str, key: &str, value: &str) -> String {
    let line = format!("{key}={}", quote(value));
    let lines: Vec<&str> = text.lines().collect();
    let mut current = "";
    let mut section_end = None; // index after the last non-blank line of the section
    for (i, l) in lines.iter().enumerate() {
        let t = l.trim();
        if let Some(name) = section_name(t) {
            current = name;
            if name == section {
                section_end = Some(i + 1);
            }
            continue;
        }
        if current != section {
            continue;
        }
        if t.split_once('=').is_some_and(|(k, _)| k.trim() == key) {
            let mut out: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
            out[i] = line;
            return join(out);
        }
        if !t.is_empty() {
            section_end = Some(i + 1);
        }
    }
    let mut out: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
    match section_end {
        Some(at) => out.insert(at, line),
        None => {
            if out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            out.push(format!("[{section}]"));
            out.push(String::new());
            out.push(line);
        }
    }
    join(out)
}

/// The `[preset.N.options]` section of the preset called `name`.
pub(crate) fn preset_options_section(text: &str, name: &str) -> Option<String> {
    let mut current = "";
    for line in text.lines() {
        let t = line.trim();
        if let Some(s) = section_name(t) {
            current = s;
        } else if current.starts_with("preset.")
            && !current.ends_with(".options")
            && t.split_once('=').is_some_and(|(k, v)| {
                k.trim() == "name" && unquote(v.trim()).as_deref() == Some(name)
            })
        {
            return Some(format!("{current}.options"));
        }
    }
    None
}

fn section_name(line: &str) -> Option<&str> {
    line.strip_prefix('[')?.strip_suffix(']')
}

fn join(lines: Vec<String>) -> String {
    let mut s = lines.join("\n");
    s.push('\n');
    s
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn unquote(v: &str) -> Option<String> {
    let inner = v.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = "config_version=5\n\n[application]\n\nconfig/name=\"Godot game\"\nrun/main_scene=\"res://scenes/main.tscn\"\n\n[display]\n\nwindow/size/viewport_width=1280\n";

    #[test]
    fn reads_string_values_by_section() {
        assert_eq!(
            get_cfg_value(PROJECT, "application", "config/name").as_deref(),
            Some("Godot game")
        );
        assert_eq!(get_cfg_value(PROJECT, "display", "config/name"), None);
        assert_eq!(
            get_cfg_value(PROJECT, "display", "window/size/viewport_width"),
            None,
            "only quoted strings"
        );
    }

    #[test]
    fn replaces_in_place_and_escapes() {
        let out = set_cfg_value(PROJECT, "application", "config/name", r#"My "Best" \ Game"#);
        assert!(
            out.contains(r#"config/name="My \"Best\" \\ Game""#),
            "{out}"
        );
        assert_eq!(
            get_cfg_value(&out, "application", "config/name").as_deref(),
            Some(r#"My "Best" \ Game"#)
        );
        assert_eq!(out.lines().count(), PROJECT.lines().count());
        assert!(out.contains("[display]\n\nwindow/size/viewport_width=1280\n"));
    }

    #[test]
    fn appends_to_the_section_or_adds_it() {
        let out = set_cfg_value(PROJECT, "application", "config/version", "1.2.0");
        let app = out.find("[application]").unwrap();
        let ver = out.find("config/version=\"1.2.0\"").unwrap();
        let disp = out.find("[display]").unwrap();
        assert!(app < ver && ver < disp, "{out}");

        let out = set_cfg_value(PROJECT, "editor", "run/x", "y");
        assert!(out.ends_with("\n\n[editor]\n\nrun/x=\"y\"\n"), "{out}");
    }

    #[test]
    fn finds_a_presets_options_section_by_name() {
        let text = "[preset.0]\n\nname=\"Linux\"\n\n[preset.0.options]\n\na=1\n\n[preset.1]\n\nname=\"Windows Desktop\"\n\n[preset.1.options]\n\nb=2\n";
        assert_eq!(
            preset_options_section(text, WINDOWS_PRESET).as_deref(),
            Some("preset.1.options")
        );
        assert_eq!(
            preset_options_section(text, LINUX_PRESET).as_deref(),
            Some("preset.0.options")
        );
        assert_eq!(preset_options_section(text, "Web"), None);
    }

    #[test]
    fn reads_project_godot_from_the_template() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../templates/godot-game");
        let c = read_project_godot(&dir).unwrap();
        assert_eq!(c.name.as_deref(), Some("Godot game"));
        assert_eq!(c.version.as_deref(), Some("0.1.0"));
        assert_eq!(c.main_scene.as_deref(), Some("res://scenes/main.tscn"));
        let presets = std::fs::read_to_string(dir.join(PRESETS_FILE)).unwrap();
        assert!(preset_options_section(&presets, LINUX_PRESET).is_some());
        assert!(preset_options_section(&presets, WINDOWS_PRESET).is_some());
    }
}
