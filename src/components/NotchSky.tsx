import { useEffect, useRef } from "react";

/**
 * macOS, expanded island: a tiny 8-bit sky in the notch-high band on either
 * side of the camera. A plane crosses left to right over drifting clouds and
 * flapping birds, then loops. Drawn on a low-res canvas (one art pixel = 2 CSS
 * px) at a choppy 12 fps for the retro feel; the CSS mask keeps the strip
 * under the notch empty, so the plane flies "behind" the camera.
 */

const PX = 2; // CSS px per art pixel
const FPS = 12;

// Sprites: "X" = lit pixel.
const PLANE = [
  "X...........",
  "XX....XX....",
  "XXXXXXXXXXX.",
  ".XXXXXXXXXXX",
  ".....XX.....",
];
const CLOUD_BIG = [
  "....XXX.....",
  "..XXXXXXX...",
  ".XXXXXXXXXX.",
  "XXXXXXXXXXXX",
];
const CLOUD_SMALL = ["..XXX..", ".XXXXX.", "XXXXXXX"];
const BIRD_UP = ["X...X", ".X.X.", "..X.."];
const BIRD_DOWN = [".....", "XX.XX", "..X.."];

type Cloud = { x: number; y: number; sprite: string[]; speed: number };
type Bird = { x: number; y: number; phase: number; speed: number };

function draw(ctx: CanvasRenderingContext2D, sprite: string[], x: number, y: number, color: string) {
  ctx.fillStyle = color;
  for (let r = 0; r < sprite.length; r++) {
    const row = sprite[r];
    for (let c = 0; c < row.length; c++) if (row[c] === "X") ctx.fillRect(Math.round(x) + c, Math.round(y) + r, 1, 1);
  }
}

export function NotchSky() {
  const ref = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

    let W = 0;
    let H = 0;
    let clouds: Cloud[] = [];
    let birds: Bird[] = [];
    let planeX = -PLANE[0].length;
    let tick = 0;

    const layout = () => {
      W = Math.max(1, Math.floor(canvas.clientWidth / PX));
      H = Math.max(1, Math.floor(canvas.clientHeight / PX));
      canvas.width = W;
      canvas.height = H;
      // Spread a few clouds and birds across the strip.
      clouds = Array.from({ length: Math.max(3, Math.round(W / 45)) }, (_, i) => ({
        x: (i * W) / Math.max(3, Math.round(W / 45)) + ((i * 37) % 17),
        y: [1, H - 5, 3, H - 4, 2][i % 5],
        sprite: i % 2 ? CLOUD_SMALL : CLOUD_BIG,
        speed: 0.12 + (i % 3) * 0.05,
      }));
      birds = Array.from({ length: 3 }, (_, i) => ({ x: W * (0.2 + i * 0.27), y: 2 + ((i * 5) % Math.max(1, H - 6)), phase: i, speed: 0.35 + i * 0.08 }));
    };

    const frame = () => {
      ctx.clearRect(0, 0, W, H);
      // A few twinkling "stars" at fixed spots.
      for (let i = 0; i < W; i += 23) {
        if ((i + tick) % 5) ctx.fillStyle = "rgba(255,255,255,0.10)";
        else ctx.fillStyle = "rgba(255,255,255,0.35)";
        ctx.fillRect(i, (i * 7) % H, 1, 1);
      }
      for (const c of clouds) draw(ctx, c.sprite, c.x, c.y, "rgba(255,255,255,0.16)");
      for (const b of birds) draw(ctx, (tick + b.phase) % 4 < 2 ? BIRD_UP : BIRD_DOWN, b.x, b.y, "rgba(255,255,255,0.5)");
      // Contrail fading behind the plane, then the plane.
      const py = Math.max(0, Math.round(H / 2) - 3);
      for (let i = 1; i <= 14; i++) {
        ctx.fillStyle = `rgba(255,255,255,${(0.28 * (1 - i / 15)).toFixed(3)})`;
        ctx.fillRect(Math.round(planeX) - i * 2, py + 3, 1, 1);
      }
      draw(ctx, PLANE, planeX, py, "rgba(255,255,255,0.92)");
    };

    const step = () => {
      tick++;
      planeX += 1;
      if (planeX > W + 30) planeX = -PLANE[0].length - 30; // loop, with a short gap
      for (const c of clouds) {
        c.x -= c.speed; // clouds drift back as the plane flies on
        if (c.x < -c.sprite[0].length) c.x = W;
      }
      for (const b of birds) {
        b.x += b.speed;
        if (b.x > W) b.x = -5;
      }
    };

    layout();
    frame();
    const ro = new ResizeObserver(() => {
      layout();
      frame();
    });
    ro.observe(canvas);
    if (reduce) return () => ro.disconnect();

    const id = window.setInterval(() => {
      step();
      frame();
    }, 1000 / FPS);
    return () => {
      ro.disconnect();
      window.clearInterval(id);
    };
  }, []);

  return <canvas ref={ref} className="notch-sky" aria-hidden />;
}
