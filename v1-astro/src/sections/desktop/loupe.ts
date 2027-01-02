// Lazy WebGL2 chroma subsampling loupe (DESIGN.md 3.2, 5).
// Draws the source tile once into a 512x256 offscreen canvas at DPR 1, uploads as RGBA8 texture,
// converts BT.709 RGB -> Y'CbCr, downsamples Cb/Cr across each 2x2 block on the 4:2:0 side and
// reconstructs with bilinear chroma; 4:4:4 passes through. Renders on input only (no rAF loop).
// Falls back to CPU 2D canvas rendering when WebGL2 is unavailable.

export interface LoupeOptions {
  sampleLines: readonly string[];
  worstLine: string;
}

const TILE_W = 512;
const TILE_H = 256;

const VS_SRC = `#version 300 es
in vec2 a_pos;
out vec2 v_uv;
void main() {
  v_uv = a_pos * 0.5 + 0.5;
  v_uv.y = 1.0 - v_uv.y;
  gl_Position = vec4(a_pos, 0.0, 1.0);
}
`;

// BT.709 RGB <-> Y'CbCr with 2x2 chroma averaging + bilinear reconstruction on the left side.
const FS_SRC = `#version 300 es
precision highp float;
uniform sampler2D u_tex;
uniform float u_split;
uniform vec2 u_texel;
in vec2 v_uv;
out vec4 outColor;

// BT.709 full-range luma/chroma matrices (matching studio/desktop 4:2:0 vs 4:4:4 behaviour)
vec3 rgbToYcc(vec3 c) {
  float y  =  0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
  float cb = -0.114572 * c.r - 0.385428 * c.g + 0.5 * c.b;
  float cr =  0.5 * c.r - 0.454153 * c.g - 0.045847 * c.b;
  return vec3(y, cb, cr);
}

vec3 yccToRgb(vec3 ycc) {
  float r = ycc.x + 1.5748 * ycc.z;
  float g = ycc.x - 0.187324 * ycc.y - 0.468124 * ycc.z;
  float b = ycc.x + 1.8556 * ycc.y;
  return clamp(vec3(r, g, b), 0.0, 1.0);
}

vec2 blockChroma(vec2 blockOriginPx) {
  vec2 p00 = (blockOriginPx + vec2(0.5, 0.5)) * u_texel;
  vec2 p10 = (blockOriginPx + vec2(1.5, 0.5)) * u_texel;
  vec2 p01 = (blockOriginPx + vec2(0.5, 1.5)) * u_texel;
  vec2 p11 = (blockOriginPx + vec2(1.5, 1.5)) * u_texel;
  vec2 c = rgbToYcc(texture(u_tex, p00).rgb).yz
         + rgbToYcc(texture(u_tex, p10).rgb).yz
         + rgbToYcc(texture(u_tex, p01).rgb).yz
         + rgbToYcc(texture(u_tex, p11).rgb).yz;
  return c * 0.25;
}

void main() {
  vec3 src = texture(u_tex, v_uv).rgb;
  if (v_uv.x >= u_split) {
    outColor = vec4(src, 1.0);
    return;
  }
  float y = rgbToYcc(src).x;
  vec2 px = v_uv / u_texel;
  // Bilinear reconstruction from 2x2 chroma block centres (odd/even subsampled grid)
  vec2 cGrid = (px - 1.0) * 0.5;
  vec2 b0 = floor(cGrid);
  vec2 f = clamp(cGrid - b0, 0.0, 1.0);
  vec2 o00 = clamp(b0 * 2.0, vec2(0.0), vec2(510.0, 254.0));
  vec2 o10 = clamp((b0 + vec2(1.0, 0.0)) * 2.0, vec2(0.0), vec2(510.0, 254.0));
  vec2 o01 = clamp((b0 + vec2(0.0, 1.0)) * 2.0, vec2(0.0), vec2(510.0, 254.0));
  vec2 o11 = clamp((b0 + vec2(1.0, 1.0)) * 2.0, vec2(0.0), vec2(510.0, 254.0));
  vec2 c0 = mix(blockChroma(o00), blockChroma(o10), f.x);
  vec2 c1 = mix(blockChroma(o01), blockChroma(o11), f.x);
  vec2 cbcr = mix(c0, c1, f.y);
  outColor = vec4(yccToRgb(vec3(y, cbcr)), 1.0);
}
`;

function drawSourceTile(opts: LoupeOptions): HTMLCanvasElement {
  const src = document.createElement('canvas');
  src.width = TILE_W;
  src.height = TILE_H;
  const ctx = src.getContext('2d');
  if (!ctx) return src;

  // --term-bg ground
  ctx.fillStyle = '#0c0c0c';
  ctx.fillRect(0, 0, TILE_W, TILE_H);

  // Subtle rule grid lines to anchor pixel alignment
  ctx.fillStyle = 'rgba(255,255,255,0.03)';
  ctx.fillRect(0, 178, TILE_W, 1);

  const mono = '"Cascadia Mono Variable", "Cascadia Mono", Consolas, monospace';
  const sans = '"Mona Sans Variable", "PingFang SC", "Microsoft YaHei UI", sans-serif';
  ctx.font = `14px ${mono}`;
  ctx.textBaseline = 'top';

  const lines = opts.sampleLines;
  const x0 = 24;
  let y = 26;
  const lineH = 28;

  // Line 0: `fn main() {`
  if (lines[0] !== undefined) {
    let x = x0;
    const kw = 'fn ';
    ctx.fillStyle = '#8db6f0';
    ctx.fillText(kw, x, y);
    x += ctx.measureText(kw).width;
    ctx.fillStyle = '#e6e7ea';
    ctx.fillText(lines[0].slice(kw.length), x, y);
    y += lineH;
  }

  // Line 1: `    let path = "直连 · 9 ms";`
  if (lines[1] !== undefined) {
    const l = lines[1];
    const q1 = l.indexOf('"');
    const q2 = l.lastIndexOf('"');
    let x = x0;
    const indent = '    ';
    ctx.fillStyle = '#e6e7ea';
    ctx.fillText(indent, x, y);
    x += ctx.measureText(indent).width;
    const kw = 'let ';
    ctx.fillStyle = '#8db6f0';
    ctx.fillText(kw, x, y);
    x += ctx.measureText(kw).width;
    if (q1 > indent.length + kw.length && q2 > q1) {
      const mid = l.slice(indent.length + kw.length, q1);
      ctx.fillStyle = '#e6e7ea';
      ctx.fillText(mid, x, y);
      x += ctx.measureText(mid).width;
      const str = l.slice(q1, q2 + 1);
      ctx.fillStyle = '#e3b34a';
      ctx.fillText(str, x, y);
      x += ctx.measureText(str).width;
      ctx.fillStyle = '#e6e7ea';
      ctx.fillText(l.slice(q2 + 1), x, y);
    } else {
      ctx.fillStyle = '#e6e7ea';
      ctx.fillText(l.slice(indent.length + kw.length), x, y);
    }
    y += lineH;
  }

  // Line 2: `    println!("{path}");`
  if (lines[2] !== undefined) {
    const l = lines[2];
    const macEnd = l.indexOf('!') + 1;
    const q1 = l.indexOf('"');
    const q2 = l.lastIndexOf('"');
    let x = x0;
    const indent = '    ';
    ctx.fillStyle = '#e6e7ea';
    ctx.fillText(indent, x, y);
    x += ctx.measureText(indent).width;
    if (macEnd > indent.length) {
      const mac = l.slice(indent.length, macEnd);
      ctx.fillStyle = '#b6a8ff';
      ctx.fillText(mac, x, y);
      x += ctx.measureText(mac).width;
    }
    const open = l.slice(Math.max(indent.length, macEnd), q1);
    ctx.fillStyle = '#e6e7ea';
    ctx.fillText(open, x, y);
    x += ctx.measureText(open).width;
    if (q1 >= 0 && q2 > q1) {
      const str = l.slice(q1, q2 + 1);
      ctx.fillStyle = '#e3b34a';
      ctx.fillText(str, x, y);
      x += ctx.measureText(str).width;
      ctx.fillStyle = '#e6e7ea';
      ctx.fillText(l.slice(q2 + 1), x, y);
    }
    y += lineH;
  }

  // Line 3: `}`
  if (lines[3] !== undefined) {
    ctx.fillStyle = '#e6e7ea';
    ctx.fillText(lines[3], x0, y);
  }

  // Cobalt band with red 18px text (worst case for 4:2:0 chroma subsampling)
  const bandY = 186;
  const bandH = 44;
  ctx.fillStyle = '#2563c9';
  ctx.fillRect(16, bandY, TILE_W - 32, bandH);
  ctx.font = `600 18px ${sans}`;
  ctx.textBaseline = 'middle';
  ctx.fillStyle = '#e5534b';
  ctx.fillText(opts.worstLine, 28, bandY + bandH / 2 + 1);

  return src;
}

function compile(gl: WebGL2RenderingContext, type: number, src: string): WebGLShader | null {
  const sh = gl.createShader(type);
  if (!sh) return null;
  gl.shaderSource(sh, src);
  gl.compileShader(sh);
  if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
    gl.deleteShader(sh);
    return null;
  }
  return sh;
}

function createGlRenderer(canvas: HTMLCanvasElement, source: HTMLCanvasElement) {
  const gl = canvas.getContext('webgl2', { antialias: false, alpha: false, preserveDrawingBuffer: true });
  if (!gl) return null;
  const vs = compile(gl, gl.VERTEX_SHADER, VS_SRC);
  const fs = compile(gl, gl.FRAGMENT_SHADER, FS_SRC);
  if (!vs || !fs) return null;
  const prog = gl.createProgram();
  if (!prog) return null;
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    gl.deleteProgram(prog);
    return null;
  }
  gl.useProgram(prog);

  const buf = gl.createBuffer();
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]), gl.STATIC_DRAW);
  const posLoc = gl.getAttribLocation(prog, 'a_pos');
  gl.enableVertexAttribArray(posLoc);
  gl.vertexAttribPointer(posLoc, 2, gl.FLOAT, false, 0, 0);

  const tex = gl.createTexture();
  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, source);

  const splitLoc = gl.getUniformLocation(prog, 'u_split');
  const texelLoc = gl.getUniformLocation(prog, 'u_texel');
  gl.uniform2f(texelLoc, 1 / TILE_W, 1 / TILE_H);

  return {
    draw(split: number) {
      gl.viewport(0, 0, TILE_W, TILE_H);
      gl.useProgram(prog);
      gl.uniform1f(splitLoc, split);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);
    },
  };
}

function create2dFallback(canvas: HTMLCanvasElement, source: HTMLCanvasElement) {
  const ctx = canvas.getContext('2d');
  const srcCtx = source.getContext('2d');
  if (!ctx || !srcCtx) return null;
  const raw = srcCtx.getImageData(0, 0, TILE_W, TILE_H);
  const sub = ctx.createImageData(TILE_W, TILE_H);
  const d = raw.data;
  const out = sub.data;

  // Precompute 2x2 block Cb/Cr averages on CPU once
  const bw = TILE_W >> 1;
  const bh = TILE_H >> 1;
  const cbGrid = new Float32Array(bw * bh);
  const crGrid = new Float32Array(bw * bh);

  for (let by = 0; by < bh; by++) {
    for (let bx = 0; bx < bw; bx++) {
      let cbSum = 0;
      let crSum = 0;
      for (let dy = 0; dy < 2; dy++) {
        for (let dx = 0; dx < 2; dx++) {
          const i = ((by * 2 + dy) * TILE_W + (bx * 2 + dx)) * 4;
          const r = d[i] / 255;
          const g = d[i + 1] / 255;
          const b = d[i + 2] / 255;
          cbSum += -0.114572 * r - 0.385428 * g + 0.5 * b;
          crSum += 0.5 * r - 0.454153 * g - 0.045847 * b;
        }
      }
      cbGrid[by * bw + bx] = cbSum * 0.25;
      crGrid[by * bw + bx] = crSum * 0.25;
    }
  }

  for (let y = 0; y < TILE_H; y++) {
    const gy = (y - 1) * 0.5;
    const by0 = Math.max(0, Math.min(bh - 1, Math.floor(gy)));
    const by1 = Math.max(0, Math.min(bh - 1, by0 + 1));
    const fy = Math.max(0, Math.min(1, gy - Math.floor(gy)));
    for (let x = 0; x < TILE_W; x++) {
      const gx = (x - 1) * 0.5;
      const bx0 = Math.max(0, Math.min(bw - 1, Math.floor(gx)));
      const bx1 = Math.max(0, Math.min(bw - 1, bx0 + 1));
      const fx = Math.max(0, Math.min(1, gx - Math.floor(gx)));
      const i = (y * TILE_W + x) * 4;
      const r = d[i] / 255;
      const g = d[i + 1] / 255;
      const b = d[i + 2] / 255;
      const luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
      const cb =
        (cbGrid[by0 * bw + bx0] * (1 - fx) + cbGrid[by0 * bw + bx1] * fx) * (1 - fy) +
        (cbGrid[by1 * bw + bx0] * (1 - fx) + cbGrid[by1 * bw + bx1] * fx) * fy;
      const cr =
        (crGrid[by0 * bw + bx0] * (1 - fx) + crGrid[by0 * bw + bx1] * fx) * (1 - fy) +
        (crGrid[by1 * bw + bx0] * (1 - fx) + crGrid[by1 * bw + bx1] * fx) * fy;
      out[i] = Math.max(0, Math.min(255, Math.round((luma + 1.5748 * cr) * 255)));
      out[i + 1] = Math.max(0, Math.min(255, Math.round((luma - 0.187324 * cb - 0.468124 * cr) * 255)));
      out[i + 2] = Math.max(0, Math.min(255, Math.round((luma + 1.8556 * cb) * 255)));
      out[i + 3] = 255;
    }
  }

  return {
    draw(split: number) {
      const splitX = Math.max(0, Math.min(TILE_W, Math.round(split * TILE_W)));
      ctx.putImageData(raw, 0, 0);
      if (splitX > 0) ctx.putImageData(sub, 0, 0, 0, 0, splitX, TILE_H);
    },
  };
}

export function startLoupe(root: HTMLElement, opts: LoupeOptions): void {
  const stage = root.querySelector<HTMLElement>('[data-loupe-stage]');
  const canvas = root.querySelector<HTMLCanvasElement>('[data-loupe-canvas]');
  const divider = root.querySelector<HTMLElement>('[data-loupe-divider]');
  const lens = root.querySelector<HTMLElement>('[data-loupe-lens]');
  const lensCanvas = root.querySelector<HTMLCanvasElement>('[data-loupe-lens-canvas]');
  if (!stage || !canvas || !divider) return;

  canvas.width = TILE_W;
  canvas.height = TILE_H;
  const source = drawSourceTile(opts);
  const renderer = createGlRenderer(canvas, source) ?? create2dFallback(canvas, source);
  if (!renderer) return;

  const lensCtx = lensCanvas?.getContext('2d') ?? null;
  if (lensCanvas) {
    lensCanvas.width = 160;
    lensCanvas.height = 160;
    if (lensCtx) lensCtx.imageSmoothingEnabled = false;
  }

  let split = 0.5;
  let pointer: { x: number; y: number } | null = null;
  const finePointer = typeof window.matchMedia === 'function' && window.matchMedia('(pointer: fine)').matches;

  const drawLens = () => {
    if (!lens || !lensCanvas || !lensCtx || !pointer || !finePointer) {
      if (lens) lens.hidden = true;
      return;
    }
    const rect = stage.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;
    lens.hidden = false;
    // 160 px lens at 4x nearest-neighbour of the 512x256 source
    const u = Math.max(0, Math.min(1, (pointer.x - rect.left) / rect.width));
    const v = Math.max(0, Math.min(1, (pointer.y - rect.top) / rect.height));
    const srcSize = 40; // 40 * 4 = 160
    const sx = Math.max(0, Math.min(TILE_W - srcSize, Math.round(u * TILE_W - srcSize / 2)));
    const sy = Math.max(0, Math.min(TILE_H - srcSize, Math.round(v * TILE_H - srcSize / 2)));

    lensCtx.clearRect(0, 0, 160, 160);
    lensCtx.drawImage(canvas, sx, sy, srcSize, srcSize, 0, 0, 160, 160);
    // Draw split line inside lens if within range
    const splitPx = split * TILE_W;
    if (splitPx >= sx && splitPx <= sx + srcSize) {
      const lx = (splitPx - sx) * 4;
      lensCtx.fillStyle = '#7db8ff';
      lensCtx.fillRect(Math.round(lx), 0, 1, 160);
    }

    const px = Math.max(0, Math.min(rect.width, pointer.x - rect.left));
    const py = Math.max(0, Math.min(rect.height, pointer.y - rect.top));
    lens.style.transform = `translate3d(${px}px, ${py}px, 0)`;
  };

  const render = () => {
    renderer.draw(split);
    const pct = Math.round(split * 100);
    divider.style.left = `${split * 100}%`;
    divider.setAttribute('aria-valuenow', String(pct));
    stage.style.setProperty('--split', `${split * 100}%`);
    drawLens();
  };

  render();

  const updateFromClientX = (clientX: number) => {
    const rect = stage.getBoundingClientRect();
    if (rect.width <= 0) return;
    split = Math.max(0.05, Math.min(0.95, (clientX - rect.left) / rect.width));
    render();
  };

  let dragging = false;

  divider.addEventListener('pointerdown', (e) => {
    dragging = true;
    divider.setPointerCapture(e.pointerId);
    updateFromClientX(e.clientX);
  });

  stage.addEventListener('pointerdown', (e) => {
    if (e.target === divider || divider.contains(e.target as Node)) return;
    dragging = true;
    stage.setPointerCapture(e.pointerId);
    updateFromClientX(e.clientX);
  });

  const onMove = (e: PointerEvent) => {
    if (e.pointerType === 'mouse' || finePointer) {
      pointer = { x: e.clientX, y: e.clientY };
    }
    if (dragging) {
      updateFromClientX(e.clientX);
    } else if (pointer) {
      drawLens();
    }
  };

  stage.addEventListener('pointermove', onMove);
  divider.addEventListener('pointermove', onMove);

  const stopDrag = () => {
    dragging = false;
  };
  stage.addEventListener('pointerup', stopDrag);
  stage.addEventListener('pointercancel', stopDrag);
  divider.addEventListener('pointerup', stopDrag);
  divider.addEventListener('pointercancel', stopDrag);

  stage.addEventListener('pointerleave', () => {
    pointer = null;
    if (lens) lens.hidden = true;
  });

  divider.addEventListener('keydown', (e) => {
    let next: number | null = null;
    if (e.key === 'ArrowLeft' || e.key === 'ArrowDown') next = split - 0.05;
    else if (e.key === 'ArrowRight' || e.key === 'ArrowUp') next = split + 0.05;
    else if (e.key === 'Home') next = 0.05;
    else if (e.key === 'End') next = 0.95;
    if (next === null) return;
    e.preventDefault();
    split = Math.max(0.05, Math.min(0.95, Math.round(next * 100) / 100));
    render();
  });

  // Re-draw once fonts finish loading so crisp Cascadia Mono glyphs appear cleanly.
  if (document.fonts && typeof document.fonts.ready?.then === 'function') {
    document.fonts.ready.then(() => {
      const fresh = drawSourceTile(opts);
      const gl = canvas.getContext('webgl2');
      if (gl) {
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, fresh);
        render();
      } else {
        const fb = create2dFallback(canvas, fresh);
        if (fb) {
          renderer.draw = fb.draw;
          render();
        }
      }
    }).catch(() => {});
  }
}
