// The flowing lilac-to-peach backdrop. The colour ramp comes from the theme's
// --hero-* variables; two layers of drifting noise bend it so it moves like
// liquid. Without WebGL the CSS gradient underneath shows instead.

import { cssVar } from "../theme";

const VERTEX = `attribute vec2 p; void main() { gl_Position = vec4(p, 0.0, 1.0); }`;

const FRAGMENT = `
precision mediump float;
uniform vec2 size;
uniform float time;
uniform float surge;
uniform vec3 stops[5];

float hash(vec2 v) { return fract(sin(dot(v, vec2(12.9898, 78.233))) * 43758.5453); }
float noise(vec2 v) {
  vec2 i = floor(v), f = fract(v);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x),
             mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float fbm(vec2 v) { return noise(v) * 0.75 + noise(v * 1.9 + 7.1) * 0.25; }

vec3 ramp(float y) {
  vec3 c = mix(stops[0], stops[1], smoothstep(0.0, 0.13, y));
  c = mix(c, stops[2], smoothstep(0.11, 0.25, y));
  c = mix(c, stops[3], smoothstep(0.22, 0.36, y));
  return mix(c, stops[4], smoothstep(0.33, 0.55, y));
}

void main() {
  vec2 uv = gl_FragCoord.xy / size;
  uv.y = 1.0 - uv.y;
  vec2 q = vec2(uv.x * 1.6, uv.y * 1.7);
  float a = fbm(q * 1.2 + vec2(time * 0.10, -time * 0.075));
  float b = fbm(q * 1.3 + a * 1.3 + vec2(-time * 0.085, time * 0.06));
  float bend = (b - 0.5) * (0.17 + 0.36 * surge) + (uv.x - 0.5) * 0.03 * sin(time * 0.3);
  vec3 c = ramp(clamp(uv.y + bend, 0.0, 1.0));
  c += smoothstep(0.55, 0.95, a) * vec3(0.04, 0.028, 0.04) * (1.0 + surge);
  gl_FragColor = vec4(c, 1.0);
}`;

/** The canvas is stretched by CSS, so a tiny buffer is enough for soft colour. */
const WIDTH = 220;
const HEIGHT = 150;
/** Half the display rate keeps the cost low while a scan is running. */
const FRAME_MS = 1000 / 30;

function rgb(hex: string): [number, number, number] {
  const n = Number.parseInt(hex.replace("#", ""), 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

export class Backdrop {
  private surge = 0;

  constructor(canvas: HTMLCanvasElement) {
    canvas.width = WIDTH;
    canvas.height = HEIGHT;
    const gl = canvas.getContext("webgl", { antialias: false, powerPreference: "low-power" });
    if (!gl) return;
    const program = gl.createProgram();
    for (const [type, source] of [
      [gl.VERTEX_SHADER, VERTEX],
      [gl.FRAGMENT_SHADER, FRAGMENT],
    ] as const) {
      const shader = gl.createShader(type);
      if (!shader) return;
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(program, shader);
    }
    gl.linkProgram(program);
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return;

    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const position = gl.getAttribLocation(program, "p");
    gl.enableVertexAttribArray(position);
    gl.vertexAttribPointer(position, 2, gl.FLOAT, false, 0, 0);
    gl.viewport(0, 0, WIDTH, HEIGHT);
    gl.uniform2f(gl.getUniformLocation(program, "size"), WIDTH, HEIGHT);
    const timeAt = gl.getUniformLocation(program, "time");
    const surgeAt = gl.getUniformLocation(program, "surge");
    const stopsAt = gl.getUniformLocation(program, "stops");

    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let flow = 4;
    let last = 0;
    const paint = (): void => {
      gl.uniform1f(timeAt, flow);
      gl.uniform1f(surgeAt, still ? 0 : this.surge);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    };
    const loadColours = (): void => {
      gl.uniform3fv(stopsAt, [1, 2, 3, 4, 5].flatMap((i) => rgb(cssVar(`--hero-${i}`))));
      paint();
    };
    window.addEventListener("themechange", loadColours);
    loadColours();
    if (still) return;

    const draw = (now: number): void => {
      requestAnimationFrame(draw);
      if (last && now - last < FRAME_MS - 2) return;
      const dt = last ? Math.min(0.1, (now - last) / 1000) : 0;
      last = now;
      this.surge *= Math.exp(-dt * 1.6);
      flow += dt * (1 + this.surge * 5);
      paint();
    };
    requestAnimationFrame(draw);
  }

  /** Sends a stronger wave through the colours, used when the page changes. */
  wave(): void {
    this.surge = 1;
  }
}
