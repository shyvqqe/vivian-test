export interface AdaptiveCardTheme {
  primaryRgb: [number, number, number];
  secondaryRgb: [number, number, number];
  highlightRgb: [number, number, number];
  cardSurface: string;
  cardBorder: string;
  backdropGradient: string;
  chipBg: string;
  chipBorder: string;
  textPrimary: string;
  textMuted: string;
  playButtonBg: string;
  ringColor: string;
}

function clampByte(n: number): number {
  return Math.max(0, Math.min(255, Math.round(n)));
}

function mixRgb(a: [number, number, number], b: [number, number, number], t: number): [number, number, number] {
  return [
    clampByte(a[0] * (1 - t) + b[0] * t),
    clampByte(a[1] * (1 - t) + b[1] * t),
    clampByte(a[2] * (1 - t) + b[2] * t),
  ];
}

function relativeLuminance([r, g, b]: [number, number, number]): number {
  return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
}

function saturation([r, g, b]: [number, number, number]): number {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  if (max === 0) return 0;
  return (max - min) / max;
}

export function buildThemeFromColors(
  dominant: [number, number, number],
  secondary: [number, number, number],
  highlight: [number, number, number],
  driftPhase = 0,
): AdaptiveCardTheme {
  // Gently breathe colors over time for 24/7 organic ambience without jarring jumps.
  const driftMix = 0.06 * (0.5 + 0.5 * Math.sin(driftPhase));
  const driftedPrimary = mixRgb(dominant, secondary, driftMix);
  const driftedSecondary = mixRgb(secondary, highlight, driftMix * 0.8);

  const deepBase = mixRgb(driftedPrimary, [16, 13, 18], 0.58);
  const warmTop = mixRgb(driftedSecondary, [28, 22, 26], 0.32);
  const glowCorner = mixRgb(highlight, driftedSecondary, 0.4);

  const cardAvgLum = relativeLuminance(mixRgb(warmTop, deepBase, 0.4));
  const isBrightBg = cardAvgLum > 0.62;

  const textPrimary = isBrightBg ? '#18141a' : '#f7f3ee';
  const textMuted = isBrightBg ? 'rgba(24, 20, 26, 0.66)' : 'rgba(247, 243, 238, 0.68)';

  const backdropGradient = [
    `radial-gradient(circle at 16% 18%, rgba(${highlight[0]}, ${highlight[1]}, ${highlight[2]}, 0.58) 0%, transparent 54%)`,
    `radial-gradient(circle at 86% 24%, rgba(${glowCorner[0]}, ${glowCorner[1]}, ${glowCorner[2]}, 0.46) 0%, transparent 56%)`,
    `radial-gradient(circle at 60% 92%, rgba(${driftedSecondary[0]}, ${driftedSecondary[1]}, ${driftedSecondary[2]}, 0.42) 0%, transparent 52%)`,
    `linear-gradient(135deg, rgb(${warmTop.join(',')}) 0%, rgb(${driftedPrimary.join(',')}) 45%, rgb(${deepBase.join(',')}) 100%)`,
  ].join(', ');

  const cardSurface = `linear-gradient(120deg, rgba(${highlight[0]}, ${highlight[1]}, ${highlight[2]}, 0.24) 0%, rgba(${driftedPrimary[0]}, ${driftedPrimary[1]}, ${driftedPrimary[2]}, 0.34) 48%, rgba(${deepBase[0]}, ${deepBase[1]}, ${deepBase[2]}, 0.56) 100%)`;

  return {
    primaryRgb: driftedPrimary,
    secondaryRgb: driftedSecondary,
    highlightRgb: highlight,
    cardSurface,
    cardBorder: isBrightBg ? 'rgba(255, 255, 255, 0.48)' : 'rgba(255, 255, 255, 0.28)',
    backdropGradient,
    chipBg: isBrightBg ? 'rgba(255, 255, 255, 0.38)' : 'rgba(20, 16, 22, 0.36)',
    chipBorder: isBrightBg ? 'rgba(24, 20, 26, 0.14)' : 'rgba(255, 255, 255, 0.22)',
    textPrimary,
    textMuted,
    playButtonBg: isBrightBg ? 'rgba(24, 20, 26, 0.16)' : 'rgba(255, 255, 255, 0.18)',
    ringColor: `rgba(${Math.min(255, highlight[0] + 65)}, ${Math.min(255, highlight[1] + 65)}, ${Math.min(255, highlight[2] + 65)}, 0.78)`,
  };
}

export function fallbackThemeForSeed(seed: string, driftPhase = 0): AdaptiveCardTheme {
  let hash = 2166136261;
  for (let i = 0; i < seed.length; i += 1) {
    hash ^= seed.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  const presets: Array<{
    primary: [number, number, number];
    secondary: [number, number, number];
    highlight: [number, number, number];
  }> = [
    { primary: [122, 96, 88], secondary: [158, 126, 114], highlight: [214, 182, 166] },
    { primary: [110, 88, 134], secondary: [152, 118, 178], highlight: [204, 180, 232] },
    { primary: [76, 108, 122], secondary: [108, 152, 168], highlight: [168, 214, 226] },
    { primary: [132, 90, 74], secondary: [176, 116, 92], highlight: [228, 174, 146] },
  ];
  const pick = presets[Math.abs(hash) % presets.length];
  return buildThemeFromColors(pick.primary, pick.secondary, pick.highlight, driftPhase);
}

export function extractThemeFromMediaElement(
  source: HTMLImageElement | HTMLVideoElement | HTMLCanvasElement,
  driftPhase = 0,
): AdaptiveCardTheme | null {
  try {
    const canvas = document.createElement('canvas');
    const size = 24;
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) return null;

    if (source instanceof HTMLVideoElement) {
      if (source.readyState < 2 || source.videoWidth === 0) return null;
    } else if (source instanceof HTMLImageElement) {
      if (!source.complete || source.naturalWidth === 0) return null;
    }

    ctx.drawImage(source, 0, 0, size, size);
    const pixels = ctx.getImageData(0, 0, size, size).data;

    let sumR = 0;
    let sumG = 0;
    let sumB = 0;
    let totalWeight = 0;

    let bestVibrant: [number, number, number] = [165, 136, 142];
    let bestScore = -1;

    let brightest: [number, number, number] = [212, 190, 184];
    let brightestLum = -1;

    for (let i = 0; i < pixels.length; i += 4) {
      const a = pixels[i + 3];
      if (a < 40) continue;
      const rgb: [number, number, number] = [pixels[i], pixels[i + 1], pixels[i + 2]];
      const sat = saturation(rgb);
      const lum = relativeLuminance(rgb);
      const weight = 0.4 + sat * 1.6;
      sumR += rgb[0] * weight;
      sumG += rgb[1] * weight;
      sumB += rgb[2] * weight;
      totalWeight += weight;

      const midBias = 1 - Math.abs(lum - 0.52);
      const vibrantScore = (sat * 1.7 + 0.25) * midBias;
      if (vibrantScore > bestScore) {
        bestScore = vibrantScore;
        bestVibrant = rgb;
      }
      if (lum > brightestLum && lum < 0.94) {
        brightestLum = lum;
        brightest = rgb;
      }
    }

    if (totalWeight <= 0) return null;
    const avg: [number, number, number] = [
      clampByte(sumR / totalWeight),
      clampByte(sumG / totalWeight),
      clampByte(sumB / totalWeight),
    ];

    return buildThemeFromColors(avg, bestVibrant, brightest, driftPhase);
  } catch {
    return null;
  }
}

export type LiveAvatarPreset = 'sunrise' | 'ocean' | 'emerald' | 'cyber' | 'amber';

export function parseLiveAvatarPreset(avatarUrl?: string | null): LiveAvatarPreset | null {
  if (!avatarUrl || !avatarUrl.toLowerCase().startsWith('live:')) return null;
  const key = avatarUrl.slice(5).toLowerCase();
  if (key === 'sunrise' || key === 'ocean' || key === 'emerald' || key === 'cyber' || key === 'amber') {
    return key;
  }
  return null;
}

export function drawLiveAvatarFrame(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  preset: LiveAvatarPreset,
  timeMs: number,
) {
  const t = timeMs * 0.00055;
  const palettes: Record<LiveAvatarPreset, [[number, number, number], [number, number, number], [number, number, number]]> = {
    sunrise: [[54, 42, 46], [176, 118, 102], [235, 198, 178]],
    ocean: [[18, 38, 64], [48, 146, 184], [142, 224, 240]],
    emerald: [[16, 48, 38], [52, 168, 122], [174, 236, 194]],
    cyber: [[42, 22, 68], [164, 72, 212], [238, 148, 228]],
    amber: [[58, 34, 18], [212, 128, 42], [248, 212, 120]],
  };
  const [dark, mid, light] = palettes[preset];
  const cycle = 0.5 + 0.5 * Math.sin(t);
  const shiftMid = mixRgb(mid, light, cycle * 0.45);

  const bg = ctx.createLinearGradient(0, 0, width, height);
  bg.addColorStop(0, `rgb(${dark.join(',')})`);
  bg.addColorStop(0.55, `rgb(${shiftMid.join(',')})`);
  bg.addColorStop(1, `rgb(${dark.join(',')})`);
  ctx.fillStyle = bg;
  ctx.fillRect(0, 0, width, height);

  for (let i = 0; i < 4; i += 1) {
    const angle = t * (0.8 + i * 0.25) + i * 1.7;
    const cx = width * (0.5 + 0.32 * Math.cos(angle));
    const cy = height * (0.5 + 0.32 * Math.sin(angle * 1.3));
    const r = width * (0.42 + 0.1 * Math.sin(t + i));
    const grad = ctx.createRadialGradient(cx, cy, 0, cx, cy, r);
    const col = i % 2 === 0 ? light : shiftMid;
    grad.addColorStop(0, `rgba(${col[0]}, ${col[1]}, ${col[2]}, 0.72)`);
    grad.addColorStop(1, `rgba(${col[0]}, ${col[1]}, ${col[2]}, 0)`);
    ctx.fillStyle = grad;
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.fill();
  }
}
