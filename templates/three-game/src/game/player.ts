import * as THREE from "three";
import type { Input } from "./input";

const SPEED = 6; // metres per second
const JUMP = 7;
const GRAVITY = 20;

/** A box the player moves with WASD or the arrow keys and Space. */
export class Player {
  readonly mesh: THREE.Mesh;
  private vy = 0;

  constructor() {
    this.mesh = new THREE.Mesh(
      new THREE.BoxGeometry(1, 1, 1),
      new THREE.MeshStandardMaterial({ color: 0x4f8cff }),
    );
    this.mesh.castShadow = true;
    this.mesh.position.y = 0.5;
  }

  update(dt: number, input: Input) {
    const { x, y } = input.axis();
    this.mesh.position.x += x * SPEED * dt;
    this.mesh.position.z -= y * SPEED * dt;

    const grounded = this.mesh.position.y <= 0.5;
    if (grounded && input.down("Space")) this.vy = JUMP;
    this.vy -= GRAVITY * dt;
    this.mesh.position.y = Math.max(0.5, this.mesh.position.y + this.vy * dt);
    if (this.mesh.position.y === 0.5) this.vy = Math.max(0, this.vy);
  }

  dispose() {
    this.mesh.geometry.dispose();
    (this.mesh.material as THREE.Material).dispose();
  }
}
