<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { Game } from "./game/Game";

const host = ref<HTMLDivElement>();
const score = ref(0);
let game: Game | undefined;

onMounted(() => {
  game = new Game(host.value!, { onScore: (s) => (score.value = s) });
  game.start();
});
onBeforeUnmount(() => game?.dispose());
</script>

<template>
  <div ref="host" class="game"></div>
  <div class="hud">
    <span>Score {{ score }}</span>
    <span class="hint">WASD or arrow keys to move, Space to jump</span>
  </div>
</template>

<style>
html,
body,
#app {
  margin: 0;
  height: 100%;
  overflow: hidden;
  background: #10131a;
}
</style>

<style scoped>
.game {
  position: fixed;
  inset: 0;
}
.hud {
  position: fixed;
  top: 12px;
  left: 16px;
  display: flex;
  gap: 16px;
  font: 600 15px/1.4 Inter, system-ui, sans-serif;
  color: #f4f6fb;
  text-shadow: 0 1px 2px #0008;
  pointer-events: none;
  user-select: none;
}
.hint {
  font-weight: 400;
  opacity: 0.75;
}
</style>
