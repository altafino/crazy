import type { Group } from "three";
import { GLTFLoader } from "three/addons/loaders/GLTFLoader.js";

const loader = new GLTFLoader();

/**
 * Loads a GLB or glTF model, e.g.
 * `import shipUrl from "@assets/ship.glb?url"; const ship = await loadModel(shipUrl);`
 */
export async function loadModel(url: string): Promise<Group> {
  const gltf = await loader.loadAsync(url);
  gltf.scene.traverse((o) => {
    o.castShadow = true;
    o.receiveShadow = true;
  });
  return gltf.scene;
}
