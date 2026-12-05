# Godot game

A 3D game made with [Godot 4](https://godotengine.org) (4.3 or newer) and GDScript.

- `project.godot`: the project settings. Open the folder in the Godot editor to edit scenes visually.
- `scenes/main.tscn`: the level: light, ground and the player.
- `scenes/player.tscn` and `scripts/player.gd`: the player, moved with WASD or the arrow keys, Space to jump.
- `scripts/input_setup.gd`: the input actions (`move_left`, `move_right`, `move_forward`, `move_back`, `jump`).
- `assets/`: models (GLB), textures (PNG) and sounds (OGG, WAV), used as `res://assets/...`.
- `export_presets.cfg`: the "Linux" and "Windows Desktop" exports AI App Studio uses for releases.
