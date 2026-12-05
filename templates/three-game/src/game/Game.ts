import * as THREE from "three";
import { Input } from "./input";
import { Player } from "./player";

const STEP = 1 / 60; // fixed update rate: game logic runs the same at any frame rate

export interface GameEvents {
  onScore?: (score: number) => void;
}

/** Owns the renderer, the scene and the loop. One per page; call dispose() when done. */
export class Game {
  private renderer: THREE.WebGLRenderer;
  private scene = new THREE.Scene();
  private camera = new THREE.PerspectiveCamera(60, 1, 0.1, 500);
  private timer = new THREE.Timer();
  private input = new Input();
  private player = new Player();
  private resize: ResizeObserver;
  private acc = 0;

  constructor(
    private host: HTMLElement,
    private events: GameEvents = {},
  ) {
    this.renderer = new THREE.WebGLRenderer({ antialias: true });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.shadowMap.enabled = true;
    host.appendChild(this.renderer.domElement);

    this.scene.background = new THREE.Color(0x10131a);
    this.scene.add(new THREE.HemisphereLight(0xdde6ff, 0x30281e, 1.2));
    const sun = new THREE.DirectionalLight(0xffffff, 2);
    sun.position.set(8, 14, 6);
    sun.castShadow = true;
    this.scene.add(sun);

    const ground = new THREE.Mesh(
      new THREE.PlaneGeometry(60, 60),
      new THREE.MeshStandardMaterial({ color: 0x2a3140 }),
    );
    ground.rotation.x = -Math.PI / 2;
    ground.receiveShadow = true;
    this.scene.add(ground, this.player.mesh);

    this.camera.position.set(0, 6, 10);
    this.resize = new ResizeObserver(() => this.fit());
    this.resize.observe(host);
    this.fit();
    this.events.onScore?.(0);
  }

  start() {
    this.renderer.setAnimationLoop((t) => this.frame(t));
  }

  private frame(time: number) {
    this.timer.update(time);
    this.acc += Math.min(this.timer.getDelta(), 0.25);
    while (this.acc >= STEP) {
      this.update(STEP);
      this.acc -= STEP;
    }
    this.renderer.render(this.scene, this.camera);
  }

  private update(dt: number) {
    this.player.update(dt, this.input);
    const p = this.player.mesh.position;
    this.camera.position.lerp(new THREE.Vector3(p.x, p.y + 6, p.z + 10), 1 - Math.exp(-5 * dt));
    this.camera.lookAt(p);
  }

  private fit() {
    const { clientWidth: w, clientHeight: h } = this.host;
    if (!w || !h) return;
    this.renderer.setSize(w, h, false);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
  }

  dispose() {
    this.renderer.setAnimationLoop(null);
    this.resize.disconnect();
    this.input.dispose();
    this.scene.traverse((o) => {
      if (o instanceof THREE.Mesh) {
        o.geometry.dispose();
        const m = o.material as THREE.Material | THREE.Material[];
        (Array.isArray(m) ? m : [m]).forEach((x) => x.dispose());
      }
    });
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}
