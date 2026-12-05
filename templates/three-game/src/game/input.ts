/** Which keys are held. Cleared when the window loses focus, so no key sticks. */
export class Input {
  private held = new Set<string>();
  private onDown = (e: KeyboardEvent) => this.held.add(e.code);
  private onUp = (e: KeyboardEvent) => this.held.delete(e.code);
  private onBlur = () => this.held.clear();

  constructor() {
    window.addEventListener("keydown", this.onDown);
    window.addEventListener("keyup", this.onUp);
    window.addEventListener("blur", this.onBlur);
  }

  down(code: string): boolean {
    return this.held.has(code);
  }

  /** Movement from WASD or the arrow keys: x is right, y is forward, both in -1..1. */
  axis(): { x: number; y: number } {
    const k = (a: string, b: string) => (this.down(a) || this.down(b) ? 1 : 0);
    const x = k("KeyD", "ArrowRight") - k("KeyA", "ArrowLeft");
    const y = k("KeyW", "ArrowUp") - k("KeyS", "ArrowDown");
    const len = Math.hypot(x, y) || 1;
    return { x: x / len, y: y / len };
  }

  dispose() {
    window.removeEventListener("keydown", this.onDown);
    window.removeEventListener("keyup", this.onUp);
    window.removeEventListener("blur", this.onBlur);
  }
}
