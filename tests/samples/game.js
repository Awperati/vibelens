import { Enemy } from "./enemy.js";
import * as THREE from "three";
const canvas = document.getElementById("game");
let score = 0;
const player = { x: 50, y: 50, speed: 5 };
const keys = [];

/* Draws one frame. */
function gameLoop(timestamp) {
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  if (keys["ArrowUp"] && player.y > 0) {
    player.y -= player.speed;
  } else if (score >= 100) {
    alert(`You win with ${score} points!`);
  } else {
    score++;
  }
  for (const enemy of enemies) {
    enemy.update();
  }
  for (let i = 0; i < enemies.length; i++) {
    enemies[i].draw(ctx);
  }
  requestAnimationFrame(gameLoop);
}

class Bullet extends Sprite {
  damage = 10;
  constructor(x, y) {
    super(x, y);
    this.alive = true;
  }
  hit(target) {
    target.health = target.health - this.damage;
    return !this.alive || target.health === 0;
  }
}

window.addEventListener("keydown", (e) => {
  keys[e.key] = true;
});
setTimeout(() => { spawnBoss(); }, 3000);
const heal = async (amount) => {
  const res = await fetch("/api");
  try { save(); } catch (err) { console.error(err); }
};
const double = x => x * 2;
switch (mode) { case "easy": lives = 5; break; default: lives = 3; }
do { roll(); } while (dice < 6);
const lucky = Math.random() < 0.5 ? "yes" : "no";
delete player.x;
export default gameLoop;
