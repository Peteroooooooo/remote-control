import { image } from '@kit.ImageKit';
import { windowEnv, WindowEnvStore } from '../state/WindowEnvStore';
import type { AmbientBlobSpec, RcPalette } from './Theme';
import {
  argbToCssRgba,
  DARK_GLASS_RIM_STOPS,
  DarkRcPalette,
  FROSTED_DARK_GLASS_FILL,
  FROSTED_LIGHT_GLASS_FILL,
  getAmbientWallpaperBlobs,
  getAmbientWallpaperStops,
  getRcPalette,
  LIGHT_GLASS_RIM_STOPS,
  OVERLAY_DARK_GLASS_FILL,
  PLAIN_DARK_GLASS_FILL,
  PLAIN_LIGHT_GLASS_FILL,
  RcRadii,
  scaleGlassBlurRadius,
  scaleGlassGradientStops,
} from './Theme';
import {
  MotionParams,
  SCALE_PRESS_BUTTON,
  SCALE_PRESS_PILL,
  SCALE_PRESS_SHEET_BUTTON,
} from './Motion';
import { GlassBackdrop, traceRoundedRect } from './GlassBackdrop';
import { GlassRimDrawModifier } from './OhosGlassEffect';

export enum PillButtonStyle {
  Primary = 0,
  Secondary = 1,
  Danger = 2,
}

export type BadgeTone = 'online' | 'direct' | 'relay' | 'warn' | 'danger' | 'offline' | 'neutral';

/**
 * Curated HarmonyOS NEXT native SymbolGlyph resources (`sys.symbol.*`).
 */
export class RcSymbols {
  static readonly BACK: Resource = $r('sys.symbol.chevron_left');
  static readonly CHEVRON_RIGHT: Resource = $r('sys.symbol.chevron_right');
  static readonly CLOSE: Resource = $r('sys.symbol.xmark');
  static readonly PLUS: Resource = $r('sys.symbol.plus');
  static readonly SETTINGS: Resource = $r('sys.symbol.gearshape');
  static readonly QR_SCAN: Resource = $r('sys.symbol.qrcode');
  static readonly DISPLAY: Resource = $r('sys.symbol.display');
  static readonly KEYBOARD: Resource = $r('sys.symbol.keyboard');
  static readonly GAMEPAD: Resource = $r('sys.symbol.gamecontroller');
  static readonly SPEAKER: Resource = $r('sys.symbol.speaker_wave_2');
  static readonly SPEAKER_MUTE: Resource = $r('sys.symbol.speaker_slash');
  static readonly LOCK: Resource = $r('sys.symbol.lock_fill');
  static readonly EYE_SLASH: Resource = $r('sys.symbol.eye_slash');
  static readonly FILE: Resource = $r('sys.symbol.doc_text');
  static readonly FOLDER: Resource = $r('sys.symbol.folder');
  static readonly REFRESH: Resource = $r('sys.symbol.arrow_clockwise');
  static readonly WIFI: Resource = $r('sys.symbol.wifi');
  static readonly ROTATE: Resource = $r('sys.symbol.rectangle_rotate');
  static readonly MORE: Resource = $r('sys.symbol.more');
  static readonly COPY: Resource = $r('sys.symbol.plus_square_on_square');
  static readonly CHECK: Resource = $r('sys.symbol.checkmark');
  static readonly POWER: Resource = $r('sys.symbol.power');
  static readonly CLIPBOARD: Resource = $r('sys.symbol.doc_plaintext');
  static readonly TOUCHPAD: Resource = $r('sys.symbol.hand_tap');
  static readonly SHIELD: Resource = $r('sys.symbol.checkmark_shield');
  static readonly TUNE: Resource = $r('sys.symbol.slider_horizontal_2');
  static readonly HELP_CIRCLE: Resource = $r('sys.symbol.questionmark_circle');
  static readonly CLOSE_SIDEBAR: Resource = $r('sys.symbol.close_sidebar');
  static readonly TEXT_CLIPBOARD: Resource = $r('sys.symbol.text_clipboard');
  static readonly ARROW_UP: Resource = $r('sys.symbol.arrow_up');
  static readonly ARROW_DOWN: Resource = $r('sys.symbol.arrow_down');
}

/**
 * Custom vector SVG media resources (`app.media.*`) extracted 1:1 from Android Material Rounded icons.
 * Render via `Image(RcMediaIcons.XXX).width(...).height(...).fillColor(...)`.
 */
export class RcMediaIcons {
  static readonly MORE_HORIZ: Resource = $r('app.media.ic_more_horiz');
  static readonly ROTATE_SCREEN: Resource = $r('app.media.ic_rotate_screen');
  static readonly MOUSE: Resource = $r('app.media.ic_mouse');
}

// ---------------------------------------------------------------------------
// Canvas2D Geometry & Specular Drawing Helpers
// ---------------------------------------------------------------------------

interface ParsedRgbaStop {
  pos: number;
  r: number;
  g: number;
  b: number;
  a: number;
  pr: number;
  pg: number;
  pb: number;
  mpr: number;
  mpg: number;
  mpb: number;
  ma: number;
}

interface ParsedAmbientBlob {
  cx: number;
  cy: number;
  invRadius: number;
  stops: Array<ParsedRgbaStop>;
}

function parseArgbStop(pos: number, hex: string): ParsedRgbaStop {
  const clean: string = hex.startsWith('#') ? hex.substring(1) : hex;
  let a: number = 255;
  let r: number = 0;
  let g: number = 0;
  let b: number = 0;
  if (clean.length === 8) {
    a = parseInt(clean.substring(0, 2), 16);
    r = parseInt(clean.substring(2, 4), 16);
    g = parseInt(clean.substring(4, 6), 16);
    b = parseInt(clean.substring(6, 8), 16);
  } else if (clean.length === 6) {
    r = parseInt(clean.substring(0, 2), 16);
    g = parseInt(clean.substring(2, 4), 16);
    b = parseInt(clean.substring(4, 6), 16);
  }
  const af: number = a / 255;
  return {
    pos: pos,
    r: r,
    g: g,
    b: b,
    a: af,
    pr: r * af,
    pg: g * af,
    pb: b * af,
    mpr: 0,
    mpg: 0,
    mpb: 0,
    ma: 0,
  };
}

function computeMonotoneTangent(dPrev: number, dNext: number): number {
  if (dPrev * dNext <= 0) {
    return 0;
  }
  return (2 * dPrev * dNext) / (dPrev + dNext);
}

/**
 * Computes Fritsch-Carlson monotone cubic Hermite tangents for radial blob stops
 * with zero slope at center (pos = 0) and at transparent outer stops (a = 0)
 * so radial glow edges have C1 continuity and zero Mach-band rings.
 */
function populateBlobTangents(stops: Array<ParsedRgbaStop>): void {
  const n: number = stops.length;
  if (n < 3) {
    return;
  }
  for (let i = 1; i < n - 1; i++) {
    const curr: ParsedRgbaStop = stops[i];
    if (curr.a <= 1e-6) {
      continue;
    }
    const prev: ParsedRgbaStop = stops[i - 1];
    const next: ParsedRgbaStop = stops[i + 1];
    const h0: number = curr.pos - prev.pos;
    const h1: number = next.pos - curr.pos;
    if (h0 <= 1e-6 || h1 <= 1e-6) {
      continue;
    }
    curr.mpr = computeMonotoneTangent((curr.pr - prev.pr) / h0, (next.pr - curr.pr) / h1);
    curr.mpg = computeMonotoneTangent((curr.pg - prev.pg) / h0, (next.pg - curr.pg) / h1);
    curr.mpb = computeMonotoneTangent((curr.pb - prev.pb) / h0, (next.pb - curr.pb) / h1);
    curr.ma = computeMonotoneTangent((curr.a - prev.a) / h0, (next.a - curr.a) / h1);
  }
}

function clampByte(v: number): number {
  if (v <= 0) {
    return 0;
  }
  if (v >= 255) {
    return 255;
  }
  return Math.round(v);
}

/**
 * Renders the ambient wallpaper (vertical gradient + radial blobs) in full floating point
 * with C1-smooth cubic Hermite radial falloff and Interleaved Gradient Noise (IGN) dithering
 * so dark OLED screens have zero concentric banding or Mach-band edges.
 */
function renderDitheredWallpaperRgba(bw: number, bh: number, isDark: boolean): ArrayBuffer {
  const rawBase: Array<[string, number]> = getAmbientWallpaperStops(isDark);
  const baseStops: Array<ParsedRgbaStop> = [];
  for (let i = 0; i < rawBase.length; i++) {
    baseStops.push(parseArgbStop(rawBase[i][1], rawBase[i][0]));
  }

  const diag: number = Math.max(bw, bh);
  const rawBlobs: Array<AmbientBlobSpec> = getAmbientWallpaperBlobs(isDark);
  const blobs: Array<ParsedAmbientBlob> = [];
  for (let i = 0; i < rawBlobs.length; i++) {
    const b: AmbientBlobSpec = rawBlobs[i];
    const parsedStops: Array<ParsedRgbaStop> = [];
    for (let j = 0; j < b.stops.length; j++) {
      parsedStops.push(parseArgbStop(b.stops[j][0], b.stops[j][1]));
    }
    populateBlobTangents(parsedStops);
    blobs.push({
      cx: bw * b.centerX,
      cy: bh * b.centerY,
      invRadius: 1 / Math.max(1, diag * b.radiusFactor),
      stops: parsedStops,
    });
  }

  const buf: ArrayBuffer = new ArrayBuffer(bw * bh * 4);
  const out: Uint8Array = new Uint8Array(buf);
  const invMaxY: number = bh > 1 ? 1 / (bh - 1) : 0;
  const baseLen: number = baseStops.length;
  const blobCount: number = blobs.length;

  let offset: number = 0;
  for (let y = 0; y < bh; y++) {
    const ty: number = y * invMaxY;
    let br: number = baseStops[baseLen - 1].r;
    let bg: number = baseStops[baseLen - 1].g;
    let bb: number = baseStops[baseLen - 1].b;
    for (let s = 0; s < baseLen - 1; s++) {
      const s0: ParsedRgbaStop = baseStops[s];
      const s1: ParsedRgbaStop = baseStops[s + 1];
      if (ty <= s1.pos || s === baseLen - 2) {
        const span: number = s1.pos - s0.pos;
        const frac: number = span > 1e-6 ? Math.max(0, Math.min(1, (ty - s0.pos) / span)) : 0;
        br = s0.r + (s1.r - s0.r) * frac;
        bg = s0.g + (s1.g - s0.g) * frac;
        bb = s0.b + (s1.b - s0.b) * frac;
        break;
      }
    }

    const ignY: number = 0.00583715 * y;
    for (let x = 0; x < bw; x++) {
      let r: number = br;
      let g: number = bg;
      let b: number = bb;

      for (let bi = 0; bi < blobCount; bi++) {
        const blob: ParsedAmbientBlob = blobs[bi];
        const dx: number = x - blob.cx;
        const dy: number = y - blob.cy;
        const distNorm: number = Math.sqrt(dx * dx + dy * dy) * blob.invRadius;
        if (distNorm >= 1.0) {
          continue;
        }
        const stops: Array<ParsedRgbaStop> = blob.stops;
        const stopCount: number = stops.length;
        let pr: number = 0;
        let pg: number = 0;
        let pb: number = 0;
        let pa: number = 0;
        for (let s = 0; s < stopCount - 1; s++) {
          const s0: ParsedRgbaStop = stops[s];
          const s1: ParsedRgbaStop = stops[s + 1];
          if (distNorm <= s1.pos || s === stopCount - 2) {
            if (s0.a <= 1e-6 && s1.a <= 1e-6) {
              break;
            }
            const span: number = s1.pos - s0.pos;
            const t: number = span > 1e-6 ? Math.max(0, Math.min(1, (distNorm - s0.pos) / span)) : 0;
            const t2: number = t * t;
            const t3: number = t2 * t;
            const h00: number = 2 * t3 - 3 * t2 + 1;
            const h10: number = (t3 - 2 * t2 + t) * span;
            const h01: number = -2 * t3 + 3 * t2;
            const h11: number = (t3 - t2) * span;
            pr = h00 * s0.pr + h10 * s0.mpr + h01 * s1.pr + h11 * s1.mpr;
            pg = h00 * s0.pg + h10 * s0.mpg + h01 * s1.pg + h11 * s1.mpg;
            pb = h00 * s0.pb + h10 * s0.mpb + h01 * s1.pb + h11 * s1.mpb;
            pa = h00 * s0.a + h10 * s0.ma + h01 * s1.a + h11 * s1.ma;
            break;
          }
        }
        if (pa > 0) {
          const invA: number = 1.0 - pa;
          r = pr + r * invA;
          g = pg + g * invA;
          b = pb + b * invA;
        }
      }

      // Interleaved Gradient Noise dither (±0.625 LSB) eliminates 8-bit OLED banding rings.
      const ign: number = (((52.9829189 * ((0.06711056 * x + ignY) % 1.0)) % 1.0) - 0.5) * 1.25;
      out[offset] = clampByte(r + ign);
      out[offset + 1] = clampByte(g + ign);
      out[offset + 2] = clampByte(b + ign);
      out[offset + 3] = 255;
      offset += 4;
    }
  }
  return buf;
}

function releasePixelMapQuietly(pm: image.PixelMap | null): void {
  if (pm === null) {
    return;
  }
  try {
    pm.release();
  } catch {
    // Ignore release error on already-freed PixelMap.
  }
}

// ---------------------------------------------------------------------------
// AmbientWallpaperBackground — 1:1 parity with Android `Theme.kt:205-297`
// ---------------------------------------------------------------------------

const WALLPAPER_LONG_EDGE_PX: number = 640;
const WALLPAPER_CACHE_MAX: number = 2;
const wallpaperCache: Map<string, image.PixelMap> = new Map<string, image.PixelMap>();

function getCachedWallpaper(key: string): image.PixelMap | undefined {
  const cached: image.PixelMap | undefined = wallpaperCache.get(key);
  if (cached !== undefined) {
    wallpaperCache.delete(key);
    wallpaperCache.set(key, cached);
  }
  return cached;
}

function putCachedWallpaper(key: string, pm: image.PixelMap): void {
  const existing: image.PixelMap | undefined = wallpaperCache.get(key);
  if (existing !== undefined) {
    wallpaperCache.delete(key);
    if (existing !== pm) {
      releasePixelMapQuietly(existing);
    }
  }
  wallpaperCache.set(key, pm);
  while (wallpaperCache.size > WALLPAPER_CACHE_MAX) {
    let oldestKey: string | undefined = undefined;
    for (const k of wallpaperCache.keys()) {
      oldestKey = k;
      break;
    }
    if (oldestKey === undefined) {
      break;
    }
    const evicted: image.PixelMap | undefined = wallpaperCache.get(oldestKey);
    wallpaperCache.delete(oldestKey);
    if (evicted !== undefined && evicted !== pm) {
      releasePixelMapQuietly(evicted);
    }
  }
}

@ComponentV2
export struct AmbientWallpaperBackground {
  @Local private env: WindowEnvStore = windowEnv;
  @Local private wallpaperPm: image.PixelMap | null = null;
  private lastW: number = 0;
  private lastH: number = 0;
  private lastKey: string = '';
  private renderGen: number = 0;

  aboutToAppear(): void {
    const w: number = this.env.windowWidthVp;
    const h: number = this.env.windowHeightVp;
    if (w > 0 && h > 0) {
      const scale: number = WALLPAPER_LONG_EDGE_PX / Math.max(w, h);
      const bw: number = Math.max(32, Math.round(w * scale));
      const bh: number = Math.max(32, Math.round(h * scale));
      const key: string = `${bw}x${bh}:${this.env.isDark ? 1 : 0}`;
      const cached: image.PixelMap | undefined = getCachedWallpaper(key);
      if (cached !== undefined) {
        this.lastW = w;
        this.lastH = h;
        this.lastKey = key;
        this.wallpaperPm = cached;
      }
    }
  }

  @Monitor('env.isDark')
  onThemeChange(): void {
    if (this.lastW > 0 && this.lastH > 0) {
      this.requestRender(this.lastW, this.lastH);
    }
  }

  aboutToDisappear(): void {
    this.renderGen++;
    this.wallpaperPm = null;
    this.lastKey = '';
  }

  private requestRender(w: number, h: number): void {
    this.lastW = w;
    this.lastH = h;
    const scale: number = WALLPAPER_LONG_EDGE_PX / Math.max(w, h);
    const bw: number = Math.max(32, Math.round(w * scale));
    const bh: number = Math.max(32, Math.round(h * scale));
    const isDark: boolean = this.env.isDark;
    const key: string = `${bw}x${bh}:${isDark ? 1 : 0}`;
    if (key === this.lastKey && this.wallpaperPm !== null) {
      return;
    }
    const cached: image.PixelMap | undefined = getCachedWallpaper(key);
    if (cached !== undefined) {
      this.lastKey = key;
      this.renderGen++;
      this.wallpaperPm = cached;
      return;
    }
    this.lastKey = key;
    const gen: number = ++this.renderGen;
    const rgba: ArrayBuffer = renderDitheredWallpaperRgba(bw, bh, isDark);
    const opts: image.InitializationOptions = {
      size: { width: bw, height: bh },
      srcPixelFormat: image.PixelMapFormat.RGBA_8888,
      pixelFormat: image.PixelMapFormat.RGBA_8888,
      alphaType: image.AlphaType.OPAQUE,
    };
    image.createPixelMap(rgba, opts)
      .then((pm: image.PixelMap): void => {
        const existing: image.PixelMap | undefined = getCachedWallpaper(key);
        if (existing !== undefined) {
          releasePixelMapQuietly(pm);
          if (gen === this.renderGen) {
            this.wallpaperPm = existing;
          }
          return;
        }
        if (gen !== this.renderGen) {
          releasePixelMapQuietly(pm);
          return;
        }
        putCachedWallpaper(key, pm);
        this.wallpaperPm = pm;
      })
      .catch(() => {
        // Fallback linearGradient remains visible.
      });
  }

  build() {
    Stack() {
      if (this.wallpaperPm !== null) {
        Image(this.wallpaperPm)
          .width('100%')
          .height('100%')
          .objectFit(ImageFit.Fill)
          .interpolation(ImageInterpolation.High)
          .draggable(false)
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width('100%')
    .height('100%')
    .linearGradient({
      angle: 180,
      colors: getAmbientWallpaperStops(this.env.isDark),
    })
    .hitTestBehavior(HitTestMode.None)
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const w: number = typeof newArea.width === 'number' ? newArea.width : 0;
      const h: number = typeof newArea.height === 'number' ? newArea.height : 0;
      if (w > 0 && h > 0) {
        this.requestRender(w, h);
      }
    })
  }
}

// ---------------------------------------------------------------------------
// FloatingGlass — 1:1 parity with Android `DesignSystem.kt:133-178`
// ---------------------------------------------------------------------------

@ComponentV2
export struct FloatingGlass {
  @Param cornerRadius: number = RcRadii.floatingGlass;
  @Param darkOverlay: boolean = false;
  @Param elevation: number = 12;
  @Param glassTranslucency: number | undefined = undefined;
  @Param glassBlur: number | undefined = undefined;
  @Param frostedFill: Array<[string, number]> | undefined = undefined;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  @Local private boxW: number = 0;
  @Local private boxH: number = 0;
  private env: WindowEnvStore = windowEnv;
  private rimModifier: GlassRimDrawModifier = new GlassRimDrawModifier(
    RcRadii.floatingGlass,
    0.9,
    DARK_GLASS_RIM_STOPS,
  );

  @Builder
  private defaultEmptyBuilder(): void {
  }

  @Computed
  get isDarkGlass(): boolean {
    return this.darkOverlay || this.env.isDark;
  }

  @Computed
  get effectiveGlassTranslucency(): number {
    return this.glassTranslucency !== undefined ? this.glassTranslucency : this.env.glassTranslucency;
  }

  @Computed
  get effectiveGlassBlur(): number {
    return this.glassBlur !== undefined ? this.glassBlur : this.env.glassBlur;
  }

  @Computed
  get isFrosted(): boolean {
    return !this.darkOverlay && this.backdrop !== undefined && this.backdrop.active;
  }

  @Computed
  get blurRadius(): number {
    if (!this.isFrosted || this.backdrop === undefined) {
      return 0;
    }
    return Math.max(0, scaleGlassBlurRadius(this.backdrop.radius, this.effectiveGlassBlur));
  }

  @Computed
  get effectiveSaturation(): number {
    if (!this.isFrosted || this.backdrop === undefined) {
      return 1.0;
    }
    return Math.min(1.15, Math.max(1.0, this.backdrop.saturation));
  }

  @Computed
  get effectiveRadius(): number {
    if (this.boxW > 0 && this.boxH > 0) {
      return Math.min(this.cornerRadius, Math.min(this.boxW, this.boxH) / 2);
    }
    return this.cornerRadius;
  }

  @Computed
  get glassFill(): Array<[string, number]> {
    const base: Array<[string, number]> = this.isFrosted
      ? (this.frostedFill ?? (this.isDarkGlass ? FROSTED_DARK_GLASS_FILL : FROSTED_LIGHT_GLASS_FILL))
      : (this.darkOverlay
        ? OVERLAY_DARK_GLASS_FILL
        : (this.env.isDark ? PLAIN_DARK_GLASS_FILL : PLAIN_LIGHT_GLASS_FILL));
    const minFactor: number = this.isDarkGlass ? 0.15 : 0.25;
    const maxFactor: number = this.isDarkGlass ? 1.35 : 1.25;
    return scaleGlassGradientStops(base, this.effectiveGlassTranslucency, minFactor, maxFactor);
  }

  @Computed
  get sheenStops(): Array<[string, number]> {
    if (this.isDarkGlass) {
      return [
        ['#14FFFFFF', 0.0],
        ['#00FFFFFF', 0.20],
      ];
    }
    return [
      ['#6BFFFFFF', 0.0],
      ['#00FFFFFF', 0.22],
    ];
  }

  private syncRimModifier(): GlassRimDrawModifier {
    return this.rimModifier.update(
      this.effectiveRadius,
      0.9,
      this.isDarkGlass ? DARK_GLASS_RIM_STOPS : LIGHT_GLASS_RIM_STOPS,
    );
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      this.content()

      if (this.boxW > 0 && this.boxH > 0) {
        // Soft top 22% specular sheen matching Android `DesignSystem.kt:137-141,222-225`
        Column()
          .width(this.boxW)
          .height(this.boxH)
          .borderRadius(this.effectiveRadius)
          .clip(true)
          .linearGradient({
            angle: 180,
            colors: this.sheenStops,
          })
          .hitTestBehavior(HitTestMode.None)
          .focusable(false)
      }
    }
    .borderRadius(this.effectiveRadius)
    .clip(true)
    .backgroundEffect(
      this.blurRadius > 0
        ? {
          radius: this.blurRadius,
          saturation: this.effectiveSaturation,
          brightness: 1.0,
          color: '#00000000',
        }
        : undefined,
    )
    .linearGradient({
      angle: 180,
      colors: this.glassFill,
    })
    .drawModifier(this.syncRimModifier())
    .shadow(
      this.elevation > 0
        ? {
          radius: this.elevation * 1.5,
          color: this.isDarkGlass ? '#9E000000' : '#3319243E',
          offsetX: 0,
          offsetY: Math.round(this.elevation * 0.35),
        }
        : { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 },
    )
    .onAreaChange((_oldArea: Area, newArea: Area) => {
      const w: number = typeof newArea.width === 'number' ? newArea.width : 0;
      const h: number = typeof newArea.height === 'number' ? newArea.height : 0;
      if (w > 0 && h > 0 && (Math.abs(w - this.boxW) > 0.5 || Math.abs(h - this.boxH) > 0.5)) {
        this.boxW = w;
        this.boxH = h;
      }
    })
  }
}

// ---------------------------------------------------------------------------
// LiquidGlassGroup & SectionHeader — 1:1 parity with Android `DesignSystem.kt:526-566`
// ---------------------------------------------------------------------------

@ComponentV2
export struct LiquidGlassGroup {
  @Param muted: boolean = false;
  @Param darkOverlay: boolean = false;
  @Param cornerRadius: number = RcRadii.card;
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  private env: WindowEnvStore = windowEnv;
  private rimModifier: GlassRimDrawModifier = new GlassRimDrawModifier(
    RcRadii.card,
    1.0,
    DARK_GLASS_RIM_STOPS,
  );

  @Builder
  private defaultEmptyBuilder(): void {
  }

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get rimStops(): Array<[number, string]> {
    const p: RcPalette = this.palette;
    return [
      [0.0, p.rimHi],
      [0.32, p.rimMid],
      [0.62, '#00000000'],
      [1.0, p.rimLo],
    ];
  }

  private syncRimModifier(): GlassRimDrawModifier {
    return this.rimModifier.update(this.cornerRadius, 1.0, this.rimStops);
  }

  build() {
    Column() {
      this.content()
    }
    .width('100%')
    .borderRadius(this.cornerRadius)
    .clip(true)
    .backgroundColor(this.muted ? this.palette.bgGroupedMuted : this.palette.bgGrouped)
    .drawModifier(this.syncRimModifier())
    .shadow(
      this.palette.isDark
        ? { radius: 0, color: '#00000000', offsetX: 0, offsetY: 0 }
        : {
          radius: this.muted ? 4 : 14,
          color: '#28192644',
          offsetX: 0,
          offsetY: this.muted ? 1 : 4,
        },
    )
  }
}

@ComponentV2
export struct SectionHeader {
  @Param title: string = '';
  @Param trailingText: string = '';
  @Param darkOverlay: boolean = false;
  @Event onTrailingClick: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  build() {
    Row() {
      Text(this.title)
        .fontSize(13)
        .fontWeight(FontWeight.Medium)
        .fontColor(this.palette.label2)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .layoutWeight(1)

      if (this.trailingText.length > 0) {
        Text(this.trailingText)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.palette.label3)
          .maxLines(1)
          .onClick(() => {
            this.onTrailingClick();
          })
      }
    }
    .width('100%')
    .padding({ left: 14, right: 14, top: 6, bottom: 6 })
    .alignItems(VerticalAlign.Center)
  }
}

// ---------------------------------------------------------------------------
// Native navigation symbols; strokeWidth remains an accepted caller parameter.
// ---------------------------------------------------------------------------

@ComponentV2
export struct BackArrowIcon {
  @Param tint: string = '#FFF5F5F7';
  @Param iconSize: number = 20;
  @Param strokeWidth: number = 1.85;

  build() {
    SymbolGlyph(RcSymbols.BACK)
      .fontSize(this.iconSize)
      .fontColor([this.tint])
      .hitTestBehavior(HitTestMode.None)
  }
}

@ComponentV2
export struct GearIcon {
  @Param tint: string = '#FFF5F5F7';
  @Param iconSize: number = 21;
  @Param strokeWidth: number = 1.5;

  build() {
    SymbolGlyph(RcSymbols.SETTINGS)
      .fontSize(this.iconSize)
      .fontColor([this.tint])
      .hitTestBehavior(HitTestMode.None)
  }
}

// ---------------------------------------------------------------------------
// LiquidNavCircleButton & NavBackButton — 1:1 parity with Android `DesignSystem.kt:480-519, 1019-1038`
// ---------------------------------------------------------------------------

@ComponentV2
export struct LiquidNavCircleButton {
  @Param btnSize: number = 36;
  @Param isEnabled: boolean = true;
  @Param accessibilityLabel: string = '';
  @Event onAction: () => void = () => {};
  @Event onHaptic: () => void = () => {};
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Builder
  private defaultEmptyBuilder(): void {
  }

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      this.content()
    }
    .width(this.btnSize)
    .height(this.btnSize)
    .borderRadius(this.btnSize / 2)
    .clip(true)
    .backgroundColor(this.palette.navBtnBg)
    .border({
      width: 0.85,
      color: this.palette.isDark ? '#29FFFFFF' : '#C7FFFFFF',
      radius: this.btnSize / 2,
    })
    .shadow({
      radius: this.palette.isDark ? 10 : 8,
      color: this.palette.isDark ? '#66000000' : '#2619233A',
      offsetX: 0,
      offsetY: 2,
    })
    .opacity(this.isEnabled ? 1.0 : 0.45)
    .scale({
      x: this.pressed && this.isEnabled ? SCALE_PRESS_BUTTON : 1.0,
      y: this.pressed && this.isEnabled ? SCALE_PRESS_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .accessibilityText(this.accessibilityLabel)
    .onTouch((event: TouchEvent) => {
      if (!this.isEnabled) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (!this.isEnabled) {
        return;
      }
      this.onHaptic();
      this.onAction();
    })
  }
}

@ComponentV2
export struct NavBackButton {
  @Param compact: boolean = false;
  @Param accessibilityLabel: string = '返回';
  @Event onAction: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return getRcPalette(this.env.isDark);
  }

  build() {
    LiquidNavCircleButton({
      btnSize: this.compact ? 34 : 36,
      accessibilityLabel: this.accessibilityLabel,
      onAction: () => {
        this.onAction();
      },
      onHaptic: () => {
        this.onHaptic();
      },
    }) {
      BackArrowIcon({
        tint: this.palette.label,
        iconSize: this.compact ? 17 : 18,
        strokeWidth: 1.9,
      })
    }
  }
}

// ---------------------------------------------------------------------------
// LiquidGlassSheetContent — 1:1 parity with Android `DesignSystem.kt:526-621`
// ---------------------------------------------------------------------------

@ComponentV2
export struct LiquidGlassSheetContent {
  @Param title: string = '';
  @Param darkOverlay: boolean = false;
  @Param backdrop: GlassBackdrop | undefined = undefined;
  @Param glassBlur: number | undefined = undefined;
  @Param closeAccessibilityText: string = '关闭';
  @Event onDismiss: () => void = () => {};
  @Event onHaptic: () => void = () => {};
  @BuilderParam content: () => void = this.defaultEmptyBuilder;

  @Local private closePressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Builder
  private defaultEmptyBuilder(): void {
  }

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get blurRadius(): number {
    if (this.darkOverlay) {
      return 0;
    }
    if (this.backdrop !== undefined && this.backdrop.active) {
      const blur: number = this.glassBlur !== undefined ? this.glassBlur : this.env.glassBlur;
      return Math.max(0, Math.round(scaleGlassBlurRadius(16, blur)));
    }
    return 0;
  }

  build() {
    Scroll() {
      Column({ space: 12 }) {
        Row() {
          Column()
            .width(36)
            .height(4.5)
            .borderRadius(3)
            .backgroundColor(argbToCssRgba(this.palette.label3, 0.55))
        }
        .width('100%')
        .justifyContent(FlexAlign.Center)
        .padding({ bottom: 2 })

        Row({ space: 12 }) {
          Text(this.title)
            .fontSize(18)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.palette.label)
            .letterSpacing(-0.2)
            .maxLines(2)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .layoutWeight(1)

          Stack({ alignContent: Alignment.Center }) {
            SymbolGlyph(RcSymbols.CLOSE)
              .fontSize(14)
              .fontColor([this.palette.label2])
              .renderingStrategy(SymbolRenderingStrategy.SINGLE)
          }
          .width(30)
          .height(30)
          .borderRadius(15)
          .backgroundColor(this.palette.bgField)
          .accessibilityText(this.closeAccessibilityText)
          .scale({
            x: this.closePressed ? SCALE_PRESS_BUTTON : 1.0,
            y: this.closePressed ? SCALE_PRESS_BUTTON : 1.0,
          })
          .animation(MotionParams.liquidPress(this.closePressed))
          .onTouch((event: TouchEvent) => {
            if (event.type === TouchType.Down) {
              this.closePressed = true;
            } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
              this.closePressed = false;
            }
          })
          .onClick(() => {
            this.onHaptic();
            this.onDismiss();
          })
        }
        .width('100%')
        .alignItems(VerticalAlign.Center)

        this.content()
      }
      .width('100%')
      .padding(18)
    }
    .scrollable(ScrollDirection.Vertical)
    .width('100%')
    .constraintSize({ maxWidth: 500, maxHeight: '100%' })
    .borderRadius(RcRadii.sheet)
    .clip(true)
    .backgroundEffect(
      this.blurRadius > 0
        ? {
          radius: this.blurRadius,
          saturation: 1.6,
          brightness: 1.0,
          color: '#00000000',
        }
        : undefined,
    )
    .backgroundColor(this.palette.sheetBg)
    .border({
      width: 1.0,
      color: this.palette.sheetBorder,
      radius: RcRadii.sheet,
    })
    .shadow({
      radius: 36,
      color: '#5A000000',
      offsetX: 0,
      offsetY: 12,
    })
    .onClick(() => {
      // Absorb taps inside sheet surface so backdrop dismiss does not fire.
    })
  }
}

// ---------------------------------------------------------------------------
// LiquidSheetButton & LiquidRowPillButton — 1:1 parity with Android `DesignSystem.kt:627-767`
// ---------------------------------------------------------------------------

@ComponentV2
export struct LiquidSheetButton {
  @Param text: string = '';
  @Param primary: boolean = false;
  @Param isEnabled: boolean = true;
  @Param busy: boolean = false;
  @Param darkOverlay: boolean = false;
  @Event onAction: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get interactive(): boolean {
    return this.isEnabled && !this.busy;
  }

  @Computed
  get contentColor(): string {
    return this.primary ? this.palette.onPrimary : this.palette.label;
  }

  @Computed
  get alphaValue(): number {
    if (this.busy) {
      return 0.65;
    }
    return this.isEnabled ? 1.0 : 0.45;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      if (this.busy) {
        LoadingProgress()
          .width(18)
          .height(18)
          .color(this.contentColor)
      } else {
        Text(this.text)
          .fontSize(15)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.contentColor)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
    }
    .width('100%')
    .height(46)
    .padding({ left: 14, right: 14 })
    .borderRadius(RcRadii.button)
    .clip(true)
    .opacity(this.alphaValue)
    .linearGradient(
      this.primary
        ? {
          angle: 180,
          colors: [
            [this.palette.primaryTop, 0.0],
            [this.palette.primaryBottom, 1.0],
          ],
        }
        : {
          angle: 180,
          colors: [
            [this.palette.bgField, 0.0],
            [this.palette.bgField, 1.0],
          ],
        },
    )
    .scale({
      x: this.pressed && this.interactive ? SCALE_PRESS_SHEET_BUTTON : 1.0,
      y: this.pressed && this.interactive ? SCALE_PRESS_SHEET_BUTTON : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .onTouch((event: TouchEvent) => {
      if (!this.interactive) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (!this.interactive) {
        return;
      }
      this.onHaptic();
      this.onAction();
    })
  }
}

@ComponentV2
export struct LiquidRowPillButton {
  @Param text: string = '';
  @Param primary: boolean = false;
  @Param isEnabled: boolean = true;
  @Param darkOverlay: boolean = false;
  @Param pillStyle: PillButtonStyle | undefined = undefined;
  @Event onAction: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get resolvedStyle(): PillButtonStyle {
    if (this.pillStyle !== undefined) {
      return this.pillStyle;
    }
    return this.primary ? PillButtonStyle.Primary : PillButtonStyle.Secondary;
  }

  @Computed
  get contentColor(): string {
    switch (this.resolvedStyle) {
      case PillButtonStyle.Primary:
        return this.palette.onPrimary;
      case PillButtonStyle.Danger:
        return this.palette.redText;
      default:
        return this.palette.label;
    }
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Stack({ alignContent: Alignment.Center }) {
        Text(this.text)
          .fontSize(12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.contentColor)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .height(32)
      .padding({ left: 14, right: 14 })
      .borderRadius(RcRadii.pill)
      .clip(true)
      .opacity(this.isEnabled ? 1.0 : 0.45)
      .linearGradient(
        this.resolvedStyle === PillButtonStyle.Primary
          ? {
            angle: 180,
            colors: [
              [this.palette.primaryTop, 0.0],
              [this.palette.primaryBottom, 1.0],
            ],
          }
          : {
            angle: 180,
            colors: [
              [this.resolvedStyle === PillButtonStyle.Danger ? this.palette.redTint : this.palette.bgField, 0.0],
              [this.resolvedStyle === PillButtonStyle.Danger ? this.palette.redTint : this.palette.bgField, 1.0],
            ],
          },
      )
    }
    .height(44)
    .margin({ top: -6, bottom: -6 })
    .scale({
      x: this.pressed && this.isEnabled ? SCALE_PRESS_PILL : 1.0,
      y: this.pressed && this.isEnabled ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
    .onTouch((event: TouchEvent) => {
      if (!this.isEnabled) {
        return;
      }
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      if (!this.isEnabled) {
        return;
      }
      this.onHaptic();
      this.onAction();
    })
  }
}

@ComponentV2
export struct LiquidRowSplitPillButton {
  @Param text: string = '';
  @Param primary: boolean = false;
  @Param isEnabled: boolean = true;
  @Param darkOverlay: boolean = false;
  @Param pillStyle: PillButtonStyle | undefined = undefined;
  @Event onAction: () => void = () => {};
  @Event onMenuAction: () => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get resolvedStyle(): PillButtonStyle {
    if (this.pillStyle !== undefined) {
      return this.pillStyle;
    }
    return this.primary ? PillButtonStyle.Primary : PillButtonStyle.Secondary;
  }

  @Computed
  get contentColor(): string {
    switch (this.resolvedStyle) {
      case PillButtonStyle.Primary:
        return this.palette.onPrimary;
      case PillButtonStyle.Danger:
        return this.palette.redText;
      default:
        return this.palette.label;
    }
  }

  @Computed
  get dividerColor(): string {
    return this.resolvedStyle === PillButtonStyle.Primary
      ? '#4DFFFFFF'
      : this.palette.separator;
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Row() {
        Stack({ alignContent: Alignment.Center }) {
          Text(this.text)
            .fontSize(12)
            .fontWeight(FontWeight.Medium)
            .fontColor(this.contentColor)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }
        .height(32)
        .padding({ left: 13, right: 10 })
        .onTouch((event: TouchEvent) => {
          if (!this.isEnabled) {
            return;
          }
          if (event.type === TouchType.Down) {
            this.pressed = true;
          } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
            this.pressed = false;
          }
        })
        .onClick(() => {
          if (!this.isEnabled) {
            return;
          }
          this.onHaptic();
          this.onAction();
        })

        Column()
          .width(0.75)
          .height(16)
          .backgroundColor(this.dividerColor)

        Stack({ alignContent: Alignment.Center }) {
          SymbolGlyph(RcSymbols.CHEVRON_RIGHT)
            .fontSize(12)
            .fontColor([this.contentColor])
            .renderingStrategy(SymbolRenderingStrategy.SINGLE)
            .rotate({ angle: 90 })
        }
        .height(32)
        .padding({ left: 7, right: 9 })
        .onTouch((event: TouchEvent) => {
          if (!this.isEnabled) {
            return;
          }
          if (event.type === TouchType.Down) {
            this.pressed = true;
          } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
            this.pressed = false;
          }
        })
        .onClick(() => {
          if (!this.isEnabled) {
            return;
          }
          this.onHaptic();
          this.onMenuAction();
        })
      }
      .height(32)
      .alignItems(VerticalAlign.Center)
      .borderRadius(RcRadii.pill)
      .clip(true)
      .opacity(this.isEnabled ? 1.0 : 0.45)
      .linearGradient(
        this.resolvedStyle === PillButtonStyle.Primary
          ? {
            angle: 180,
            colors: [
              [this.palette.primaryTop, 0.0],
              [this.palette.primaryBottom, 1.0],
            ],
          }
          : {
            angle: 180,
            colors: [
              [this.resolvedStyle === PillButtonStyle.Danger ? this.palette.redTint : this.palette.bgField, 0.0],
              [this.resolvedStyle === PillButtonStyle.Danger ? this.palette.redTint : this.palette.bgField, 1.0],
            ],
          },
      )
    }
    .height(44)
    .margin({ top: -6, bottom: -6 })
    .scale({
      x: this.pressed && this.isEnabled ? SCALE_PRESS_PILL : 1.0,
      y: this.pressed && this.isEnabled ? SCALE_PRESS_PILL : 1.0,
    })
    .animation(MotionParams.liquidPress(this.pressed))
  }
}

// ---------------------------------------------------------------------------
// LiquidIconTile & DeviceFormIcon — 1:1 parity with Android `DesignSystem.kt:774-1013`
// ---------------------------------------------------------------------------

@ComponentV2
export struct LiquidIconTile {
  @Param symbol: Resource = RcSymbols.DISPLAY;
  @Param darkOverlay: boolean = false;
  @Param tint: string | undefined = undefined;
  @Param containerTint: string | undefined = undefined;
  @Param tileSize: number = 40;
  @Param cornerRadius: number = RcRadii.tile;

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      SymbolGlyph(this.symbol)
        .fontSize(Math.round(this.tileSize * 0.52))
        .fontColor([this.tint ?? this.palette.label])
        .renderingStrategy(SymbolRenderingStrategy.SINGLE)
    }
    .width(this.tileSize)
    .height(this.tileSize)
    .borderRadius(this.cornerRadius)
    .clip(true)
    .linearGradient(
      this.containerTint !== undefined
        ? {
          angle: 180,
          colors: [
            [this.containerTint, 0.0],
            [this.containerTint, 1.0],
          ],
        }
        : {
          angle: 180,
          colors: [
            [this.palette.iconTileTop, 0.0],
            [this.palette.iconTileBottom, 1.0],
          ],
        },
    )
    .border({
      width: 0.6,
      color: this.palette.isDark ? '#24FFFFFF' : '#C7FFFFFF',
      radius: this.cornerRadius,
    })
  }
}

@ComponentV2
export struct DeviceFormIcon {
  @Param form: string = 'desktop';
  @Param offline: boolean = false;
  @Param asking: boolean = false;
  @Param remembered: boolean = false;
  @Param darkOverlay: boolean = false;

  @Local private env: WindowEnvStore = windowEnv;
  private settings: RenderingContextSettings = new RenderingContextSettings(true);
  private glyphCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private checkCtx: CanvasRenderingContext2D = new CanvasRenderingContext2D(this.settings);
  private glyphReady: boolean = false;
  private checkReady: boolean = false;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get showTrust(): boolean {
    return this.remembered && !this.offline && !this.asking;
  }

  @Computed
  get iconTint(): string {
    if (this.asking) {
      return '#FFFFFFFF';
    }
    if (this.offline) {
      return this.palette.label2;
    }
    return this.palette.label;
  }

  @Monitor('form', 'offline', 'asking', 'remembered', 'env.isDark', 'darkOverlay')
  onVisualChange(): void {
    this.drawGlyph();
    this.drawTrustCheck();
  }

  private drawGlyph(): void {
    if (!this.glyphReady) {
      return;
    }
    const w = this.glyphCtx.width;
    const h = this.glyphCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.glyphCtx;
    ctx.clearRect(0, 0, w, h);

    const u = Math.min(w, h) / 24;
    const tintCss = argbToCssRgba(this.iconTint);
    const fillCss = argbToCssRgba(this.iconTint, this.asking ? 0.16 : 0.10);
    ctx.strokeStyle = tintCss;
    ctx.fillStyle = fillCss;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';

    const kind = this.form.toLowerCase();
    if (kind === 'laptop') {
      traceRoundedRect(ctx, 4.5 * u, 5 * u, 15 * u, 10.5 * u, 1.8 * u);
      ctx.fill();
      ctx.lineWidth = 1.65 * u;
      ctx.stroke();

      ctx.beginPath();
      ctx.moveTo(2.5 * u, 18.2 * u);
      ctx.lineTo(21.5 * u, 18.2 * u);
      ctx.lineWidth = 2.05 * u;
      ctx.stroke();
    } else if (kind === 'phone') {
      traceRoundedRect(ctx, 7 * u, 2.5 * u, 10 * u, 19 * u, 2.4 * u);
      ctx.fill();
      ctx.lineWidth = 1.65 * u;
      ctx.stroke();

      ctx.beginPath();
      ctx.moveTo(10.2 * u, 18.4 * u);
      ctx.lineTo(13.8 * u, 18.4 * u);
      ctx.lineWidth = 1.6 * u;
      ctx.stroke();
    } else if (kind === 'tablet') {
      traceRoundedRect(ctx, 3.5 * u, 5 * u, 17 * u, 14 * u, 2.4 * u);
      ctx.fill();
      ctx.lineWidth = 1.65 * u;
      ctx.stroke();

      ctx.beginPath();
      ctx.moveTo(10 * u, 16.4 * u);
      ctx.lineTo(14 * u, 16.4 * u);
      ctx.lineWidth = 1.6 * u;
      ctx.stroke();
    } else {
      traceRoundedRect(ctx, 3 * u, 4 * u, 18 * u, 12.5 * u, 2.4 * u);
      ctx.fill();
      ctx.lineWidth = 1.65 * u;
      ctx.stroke();

      ctx.beginPath();
      ctx.moveTo(12 * u, 16.5 * u);
      ctx.lineTo(12 * u, 20 * u);
      ctx.moveTo(9 * u, 20 * u);
      ctx.lineTo(15 * u, 20 * u);
      ctx.lineWidth = 1.65 * u;
      ctx.stroke();
    }
  }

  private drawTrustCheck(): void {
    if (!this.checkReady) {
      return;
    }
    const w = this.checkCtx.width;
    const h = this.checkCtx.height;
    if (w <= 0 || h <= 0) {
      return;
    }
    const ctx = this.checkCtx;
    ctx.clearRect(0, 0, w, h);
    const u = Math.min(w, h) / 12;
    ctx.beginPath();
    ctx.moveTo(2.4 * u, 6.3 * u);
    ctx.lineTo(4.8 * u, 8.7 * u);
    ctx.lineTo(9.6 * u, 3.6 * u);
    ctx.strokeStyle = argbToCssRgba(this.palette.trustFg);
    ctx.lineWidth = 2.4 * u;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    ctx.stroke();
  }

  build() {
    Stack({ alignContent: Alignment.BottomEnd }) {
      Stack({ alignContent: Alignment.Center }) {
        Canvas(this.glyphCtx)
          .width(22)
          .height(22)
          .hitTestBehavior(HitTestMode.None)
          .onReady(() => {
            this.glyphReady = true;
            this.drawGlyph();
          })
          .onAreaChange(() => {
            this.drawGlyph();
          })
      }
      .width('100%')
      .height('100%')
      .borderRadius(RcRadii.tile)
      .clip(true)
      .linearGradient(
        this.asking
          ? {
            angle: 135,
            colors: [
              ['#FFFFD166', 0.0],
              ['#FFFF9F0A', 1.0],
            ],
          }
          : (this.offline
            ? {
              angle: 180,
              colors: [
                [this.palette.iconTileOff, 0.0],
                [this.palette.iconTileOff, 1.0],
              ],
            }
            : {
              angle: 180,
              colors: [
                [this.palette.iconTileTop, 0.0],
                [this.palette.iconTileBottom, 1.0],
              ],
            }),
      )
      .border(
        !this.asking && !this.offline
          ? {
            width: 0.6,
            color: this.palette.isDark ? '#24FFFFFF' : '#C7FFFFFF',
            radius: RcRadii.tile,
          }
          : { width: 0, color: '#00000000' },
      )

      if (this.showTrust) {
        Stack({ alignContent: Alignment.Center }) {
          Stack({ alignContent: Alignment.Center }) {
            Canvas(this.checkCtx)
              .width(8.5)
              .height(8.5)
              .hitTestBehavior(HitTestMode.None)
              .onReady(() => {
                this.checkReady = true;
                this.drawTrustCheck();
              })
              .onAreaChange(() => {
                this.drawTrustCheck();
              })
          }
          .width('100%')
          .height('100%')
          .borderRadius(RcRadii.pill)
          .backgroundColor(this.palette.trustBg)
        }
        .width(16)
        .height(16)
        .padding(1.6)
        .borderRadius(RcRadii.pill)
        .backgroundColor(this.palette.trustCut)
        .offset({ x: 3.5, y: 3.5 })
      }
    }
    .width(40)
    .height(40)
    .clip(false)
  }
}

// ---------------------------------------------------------------------------
// StatusDot, StatusBadge & HairlineDivider — 1:1 parity with Android `DesignSystem.kt:1044-1133`
// ---------------------------------------------------------------------------

@ComponentV2
export struct StatusDot {
  @Param color: string = '#FF30D158';
  @Param breathing: boolean = false;
  @Param dotSize: number = 6.5;

  @Local private dotOpacity: number = 1.0;
  @Local private env: WindowEnvStore = windowEnv;
  private mounted: boolean = false;
  private startTimer: number = -1;

  private clearStartTimer(): void {
    if (this.startTimer >= 0) {
      clearTimeout(this.startTimer);
      this.startTimer = -1;
    }
  }

  private applyBreathingAnimation(): void {
    this.clearStartTimer();
    if (!this.mounted) {
      return;
    }
    this.startTimer = setTimeout(() => {
      this.startTimer = -1;
      if (!this.mounted) {
        return;
      }
      if (this.breathing && this.env.pageVisible) {
        this.dotOpacity = 1.0;
        try {
          this.getUIContext().animateTo(
            {
              duration: 1500,
              curve: Curve.FastOutSlowIn,
              iterations: -1,
              playMode: PlayMode.Alternate,
            },
            () => {
              this.dotOpacity = 0.45;
            },
          );
        } catch {
          this.dotOpacity = 1.0;
        }
      } else {
        try {
          this.getUIContext().animateTo(
            {
              duration: 120,
              curve: Curve.EaseOut,
              iterations: 1,
            },
            () => {
              this.dotOpacity = 1.0;
            },
          );
        } catch {
          this.dotOpacity = 1.0;
        }
      }
    }, 16);
  }

  @Monitor('breathing', 'env.pageVisible')
  onBreathingChanged(): void {
    this.applyBreathingAnimation();
  }

  aboutToDisappear(): void {
    this.mounted = false;
    this.clearStartTimer();
  }

  build() {
    Circle({ width: this.dotSize, height: this.dotSize })
      .fill(this.color)
      .opacity(this.dotOpacity)
      .onAppear(() => {
        this.mounted = true;
        this.applyBreathingAnimation();
      })
  }
}

@ComponentV2
export struct StatusBadge {
  @Param text: string = '';
  @Param tone: BadgeTone = 'neutral';
  @Param breathing: boolean = false;
  @Param compact: boolean = false;
  @Param showDot: boolean = true;
  @Param symbol: Resource | undefined = undefined;
  @Param darkOverlay: boolean = false;

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get dotColor(): string {
    const p = this.palette;
    switch (this.tone) {
      case 'online':
      case 'direct':
        return p.green;
      case 'relay':
      case 'warn':
        return p.warn;
      case 'danger':
        return p.red;
      case 'offline':
        return p.label3;
      default:
        return p.label2;
    }
  }

  @Computed
  get textColor(): string {
    const p = this.palette;
    switch (this.tone) {
      case 'online':
      case 'direct':
        return p.greenText;
      case 'relay':
      case 'warn':
        return p.warnText;
      case 'danger':
        return p.redText;
      case 'offline':
        return p.label3;
      default:
        return p.label2;
    }
  }

  @Computed
  get badgeBg(): string {
    const p = this.palette;
    switch (this.tone) {
      case 'online':
      case 'direct':
        return p.greenTint;
      case 'relay':
      case 'warn':
        return p.warnTint;
      case 'danger':
        return p.redTint;
      default:
        return p.bgField;
    }
  }

  build() {
    Row({ space: 5 }) {
      if (this.showDot) {
        StatusDot({
          color: this.dotColor,
          breathing: this.breathing,
          dotSize: 6.5,
        })
      }
      if (this.symbol !== undefined) {
        SymbolGlyph(this.symbol)
          .fontSize(this.compact ? 11 : 12)
          .fontColor([this.textColor])
          .renderingStrategy(SymbolRenderingStrategy.SINGLE)
      }
      if (this.text.length > 0) {
        Text(this.text)
          .fontSize(this.compact ? 11 : 12)
          .fontWeight(FontWeight.Medium)
          .fontColor(this.textColor)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
    }
    .padding({
      left: this.compact ? 7 : 9,
      right: this.compact ? 7 : 9,
      top: this.compact ? 3 : 4,
      bottom: this.compact ? 3 : 4,
    })
    .alignItems(VerticalAlign.Center)
    .borderRadius(RcRadii.pill)
    .backgroundColor(this.badgeBg)
  }
}

@ComponentV2
export struct HairlineDivider {
  @Param insetStart: number = 0;
  @Param insetEnd: number = 0;
  @Param darkOverlay: boolean = false;

  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  build() {
    Row() {
      Column()
        .width('100%')
        .height(0.5)
        .backgroundColor(this.palette.separator)
    }
    .width('100%')
    .padding({ left: this.insetStart, right: this.insetEnd })
  }
}

// ---------------------------------------------------------------------------
// RcSwitch — 1:1 parity with Android `DesignSystem.kt:1219-1305`
// ---------------------------------------------------------------------------

@ComponentV2
export struct RcSwitch {
  @Param checked: boolean = false;
  @Param darkOverlay: boolean = true;
  @Event onCheckedChange: (checked: boolean) => void = () => {};
  @Event onHaptic: () => void = () => {};

  @Local private pressed: boolean = false;
  private env: WindowEnvStore = windowEnv;

  @Computed
  get palette(): RcPalette {
    return this.darkOverlay ? DarkRcPalette : getRcPalette(this.env.isDark);
  }

  @Computed
  get trackW(): number {
    return this.darkOverlay ? 46 : 44;
  }

  @Computed
  get knobW(): number {
    if (this.pressed) {
      return this.darkOverlay ? 27 : 26;
    }
    return 22;
  }

  @Computed
  get knobX(): number {
    return this.checked ? Math.max(0, this.trackW - 4 - this.knobW) : 0;
  }

  @Computed
  get trackColor(): string {
    if (this.darkOverlay) {
      return this.checked ? '#66FFFFFF' : '#24FFFFFF';
    }
    return this.checked ? this.palette.green : this.palette.segTrack;
  }

  @Computed
  get knobColor(): string {
    return '#FFFFFFFF';
  }

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Stack({ alignContent: Alignment.TopStart }) {
        Column()
          .width(this.knobW)
          .height(22)
          .borderRadius(RcRadii.pill)
          .backgroundColor(this.knobColor)
          .shadow({
            radius: this.darkOverlay ? 5 : 3.5,
            color: this.darkOverlay ? '#47000000' : this.palette.segThumbShadow,
            offsetX: 0,
            offsetY: 1,
          })
          .translate({ x: this.knobX, y: 0 })
          .animation(MotionParams.switchToggle())
      }
      .width(this.trackW)
      .height(26)
      .padding(2)
      .borderRadius(RcRadii.pill)
      .clip(true)
      .backgroundColor(this.trackColor)
      .animation(MotionParams.switchTrack(this.darkOverlay))
      .border(
        this.darkOverlay
          ? {
            width: 0.65,
            color: this.checked ? '#5EFFFFFF' : '#1CFFFFFF',
            radius: RcRadii.pill,
          }
          : { width: 0, color: '#00000000' },
      )
    }
    .height(44)
    .margin({ top: -9, bottom: -9 })
    .onTouch((event: TouchEvent) => {
      if (event.type === TouchType.Down) {
        this.pressed = true;
      } else if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.pressed = false;
      }
    })
    .onClick(() => {
      this.onHaptic();
      this.onCheckedChange(!this.checked);
    })
  }
}
