//! Rules for Claude in game projects: how the engine's project is laid out, what Studio relies on,
//! and which file formats game assets use. Appended to the system prompt for three.js and Godot
//! games (the project's kind, from project.json); apps get none.

use crate::domain::ProjectKind;
use crate::services::crafts::ASSETS_DIR;
use crate::services::projects::godot::{LINUX_PRESET, WINDOWS_PRESET};

pub(crate) fn game_rules(kind: ProjectKind) -> Option<String> {
    let engine = match kind {
        ProjectKind::App => return None,
        ProjectKind::ThreeGame => three_rules(),
        ProjectKind::GodotGame => godot_rules(),
    };
    Some(format!("{engine}\n{}", asset_rules(kind)))
}

fn three_rules() -> String {
    "This project is a 3D game made with three.js in a Tauri 2 + Vue 3 app.\n\
     - Game code lives in `src/game/` as plain TypeScript: `Game.ts` owns the renderer, the scene and the loop, `input.ts` the keys, `loader.ts` loads models, `player.ts` the player. Add new game objects there as classes with `update(dt)` and `dispose()`.\n\
     - Vue is only for the HUD, menus and overlays (`src/App.vue` and components). Don't put per-frame logic in Vue reactivity.\n\
     - Keep one renderer and one loop (`renderer.setAnimationLoop`). Movement and timers use the fixed step `dt`, never the frame count.\n\
     - Dispose geometries, materials, textures and listeners you create when they are removed.\n\
     - Import add-ons from `three/addons/...`. The app runs offline: no CDN or network imports, and every asset is a file in the project.\n\
     - Keep it running at 60 fps on an ordinary laptop: reuse geometries and materials, and watch the draw calls."
        .into()
}

fn godot_rules() -> String {
    format!(
        "This project is a Godot 4 game (Godot 4.3 or newer, GDScript). There is no package.json, Rust or Tauri here.\n\
         - Write typed GDScript (`var speed: float`, `-> void`) in `scripts/`, scenes in `scenes/`. No C#.\n\
         - `.tscn` and `.tres` are text, but edit them carefully: every `ext_resource`/`sub_resource` id must match its uses, and `load_steps` must count the resources. For big changes, build nodes in a script instead.\n\
         - Input actions are added in `scripts/input_setup.gd`; add new actions there, not in project.godot.\n\
         - Never edit or commit `.godot/` (Godot's cache) or `build/`. Commit the `.import` and `.uid` files Godot writes next to assets and scripts.\n\
         - Studio owns `config/name` and `config/version` in project.godot and the export presets \"{LINUX_PRESET}\" and \"{WINDOWS_PRESET}\" in export_presets.cfg: keep their names and don't remove them.\n\
         - Check your work with `godot --headless --path . --import` (imports assets and reports script errors) and `godot --headless --path . --quit-after 120` (runs the main scene briefly). Fix every `SCRIPT ERROR` and `Parse Error`.\n\
         - Save game data under `user://`, never next to the game."
    )
}

fn asset_rules(kind: ProjectKind) -> String {
    let use_them = if kind == ProjectKind::GodotGame {
        format!(
            "Godot imports what you put in `{ASSETS_DIR}/` by itself; refer to it as `res://{ASSETS_DIR}/name.glb` (or `preload(...)`)."
        )
    } else {
        format!(
            "Import them by URL, e.g. `import shipUrl from \"@assets/ship.glb?url\"` (`@assets` is the `{ASSETS_DIR}/` folder), and load models with `loadModel` from `src/game/loader.ts`."
        )
    };
    format!(
        "Game assets go in the project's `{ASSETS_DIR}/` folder:\n\
         - 3D models: GLB (binary glTF 2.0), Y up, 1 unit = 1 metre, textures embedded.\n\
         - Textures and sprites: PNG. Music and loops: OGG Vorbis. Short sound effects: WAV.\n\
         - {use_them}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_games_get_rules() {
        assert_eq!(game_rules(ProjectKind::App), None);
        let three = game_rules(ProjectKind::ThreeGame).unwrap();
        assert!(three.contains("three.js") && three.contains("src/game/"));
        assert!(three.contains("@assets/ship.glb?url") && three.contains("GLB"));
        assert!(!three.contains("res://"));
        let godot = game_rules(ProjectKind::GodotGame).unwrap();
        assert!(godot.contains("Godot 4") && godot.contains("GDScript"));
        assert!(godot.contains("\"Linux\"") && godot.contains("\"Windows Desktop\""));
        assert!(godot.contains("res://assets/") && godot.contains("OGG"));
        assert!(!godot.contains("@assets"));
    }
}
