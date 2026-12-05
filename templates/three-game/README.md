# three.js game

A 3D game made with [three.js](https://threejs.org), Vue 3 and Tauri 2.

- `src/game/Game.ts`: the renderer, the scene and the game loop (a fixed 60 updates per second).
- `src/game/player.ts`: the player, moved with WASD or the arrow keys.
- `src/game/input.ts`: which keys are held.
- `src/game/loader.ts`: loads GLB/glTF models.
- `assets/`: models (GLB), textures (PNG) and sounds (OGG, WAV). Import them as
  `import url from "@assets/ship.glb?url"`.
- `src/App.vue`: the window: the game canvas plus Vue for the HUD and menus.
