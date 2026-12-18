<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { useI18n } from '@/i18n';
import { computeLiveDuckingKeyframes, evaluateDuckingGainLinear } from '@/services/previewAudio';
import { applySnap, collectSnapTargets } from '@/services/snapping';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import { formatTimecode, type SegmentSpan, type ShortSpec } from '@/types/storyboard';

// Layout geometry (px)
const LABEL_WIDTH = 96;
const RULER_HEIGHT = 24;
const SHORTS_Y = RULER_HEIGHT;
const SHORTS_H = 26;
const VISUALS_Y = SHORTS_Y + SHORTS_H;
const VISUALS_H = 74;
const VOICEOVER_Y = VISUALS_Y + VISUALS_H;
const VOICEOVER_H = 50;
const MUSIC_Y = VOICEOVER_Y + VOICEOVER_H;
const MUSIC_H = 48;
const CANVAS_HEIGHT = MUSIC_Y + MUSIC_H;

const MIN_PX_PER_SEC = 8;
const MAX_PX_PER_SEC = 240;
const DEFAULT_PX_PER_SEC = 36;
const EDGE_HIT_PX = 8;
const DRAG_THRESHOLD_PX = 5;
const MIN_SEGMENT_SEC = 0.25;
const MIN_SHORT_SEC = 0.5;

// Palette matching `leonardo-dark`
const COLOR_BG = '#070c14';
const COLOR_GUTTER = '#0a1220';
const COLOR_TRACK_WELL = '#0e1726';
const COLOR_TRACK_ALT = '#0c1422';
const COLOR_BORDER = 'rgba(148, 163, 184, 0.14)';
const COLOR_TEXT = '#e2e8f0';
const COLOR_MUTED = 'rgba(148, 163, 184, 0.65)';
const COLOR_PRIMARY = '#22d3ee';
const COLOR_PRIMARY_FILL = 'rgba(14, 165, 233, 0.22)';
const COLOR_PRIMARY_FILL_SEL = 'rgba(34, 211, 238, 0.30)';
const COLOR_ACCENT = '#fbbf24';
const COLOR_ACCENT_FILL = 'rgba(245, 158, 11, 0.20)';
const COLOR_ACCENT_FILL_SEL = 'rgba(251, 191, 36, 0.32)';
const COLOR_VO_WAVE = 'rgba(16, 185, 129, 0.78)';
const COLOR_VO_SPEECH = 'rgba(16, 185, 129, 0.10)';
const COLOR_MUSIC_WAVE = 'rgba(168, 85, 247, 0.52)';
const COLOR_MUSIC_WAVE_OFF = 'rgba(148, 163, 184, 0.22)';
const COLOR_DUCK_CURVE = '#38bdf8';
const COLOR_SNAP = '#fbbf24';

type DragMode =
  | { kind: 'none' }
  | { kind: 'scrub' }
  | {
      kind: 'trim-segment';
      segmentId: string;
      startSec: number;
      startX: number;
      origDurationSec: number;
    }
  | {
      kind: 'reorder-segment';
      fromIndex: number;
      segmentId: string;
      label: string;
      startX: number;
      currentX: number;
      started: boolean;
      targetIndex: number;
    }
  | {
      kind: 'resize-short';
      shortIndex: number;
      edge: 'left' | 'right';
      origStartSec: number;
      origEndSec: number;
    };

const { t } = useI18n();
const store = useStoryforgeStore();

const containerRef = ref<HTMLDivElement | null>(null);
const canvasRef = ref<HTMLCanvasElement | null>(null);
const scrollbarRef = ref<HTMLDivElement | null>(null);

const viewportWidth = ref<number>(900);
const pixelsPerSec = ref<number>(DEFAULT_PX_PER_SEC);
const scrollLeftPx = ref<number>(0);
const cursorStyle = ref<string>('default');
const activeSnapTimeSec = ref<number | null>(null);

let dragState: DragMode = { kind: 'none' };
let rafDrawId: number | null = null;
let resizeObserver: ResizeObserver | null = null;
let syncingScrollbar = false;

const imageCache = new Map<string, HTMLImageElement>();
const failedImageUrls = new Set<string>();

const timelineDurationSec = computed<number>(() => Math.max(store.totalDurationSec + 4, 30));

const contentWidthPx = computed<number>(() =>
  Math.max(
    viewportWidth.value - LABEL_WIDTH,
    Math.ceil(timelineDurationSec.value * pixelsPerSec.value),
  ),
);

const totalScrollWidthPx = computed<number>(() => LABEL_WIDTH + contentWidthPx.value);

const zoomPercent = computed<number>(() =>
  Math.round((pixelsPerSec.value / DEFAULT_PX_PER_SEC) * 100),
);

const maxScrollLeft = computed<number>(() =>
  Math.max(0, contentWidthPx.value - Math.max(0, viewportWidth.value - LABEL_WIDTH)),
);

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

function timeToCanvasX(sec: number): number {
  return LABEL_WIDTH + sec * pixelsPerSec.value - scrollLeftPx.value;
}

function canvasXToTime(x: number): number {
  return Math.max(0, (x - LABEL_WIDTH + scrollLeftPx.value) / pixelsPerSec.value);
}

function syncScrollbarEl(): void {
  const el = scrollbarRef.value;
  if (!el) {
    return;
  }
  syncingScrollbar = true;
  if (Math.abs(el.scrollLeft - scrollLeftPx.value) > 1) {
    el.scrollLeft = scrollLeftPx.value;
  }
  syncingScrollbar = false;
}

function setScrollLeft(next: number): void {
  scrollLeftPx.value = clamp(next, 0, maxScrollLeft.value);
  syncScrollbarEl();
  scheduleDraw();
}

function handleScrollbarScroll(): void {
  if (syncingScrollbar || !scrollbarRef.value) {
    return;
  }
  scrollLeftPx.value = clamp(scrollbarRef.value.scrollLeft, 0, maxScrollLeft.value);
  scheduleDraw();
}

function zoomAt(anchorCanvasX: number, factor: number): void {
  const oldPx = pixelsPerSec.value;
  const newPx = clamp(oldPx * factor, MIN_PX_PER_SEC, MAX_PX_PER_SEC);
  if (Math.abs(newPx - oldPx) < 0.01) {
    return;
  }
  const anchorTime = Math.max(0, (anchorCanvasX - LABEL_WIDTH + scrollLeftPx.value) / oldPx);
  pixelsPerSec.value = newPx;
  const newScroll = anchorTime * newPx - (anchorCanvasX - LABEL_WIDTH);
  scrollLeftPx.value = clamp(newScroll, 0, maxScrollLeft.value);
  syncScrollbarEl();
  scheduleDraw();
}

function zoomIn(): void {
  const centerX = LABEL_WIDTH + Math.max(0, viewportWidth.value - LABEL_WIDTH) / 2;
  zoomAt(centerX, 1.25);
}

function zoomOut(): void {
  const centerX = LABEL_WIDTH + Math.max(0, viewportWidth.value - LABEL_WIDTH) / 2;
  zoomAt(centerX, 0.8);
}

function zoomToFit(): void {
  const trackViewport = Math.max(120, viewportWidth.value - LABEL_WIDTH - 24);
  const targetDur = Math.max(store.totalDurationSec + 1, 10);
  pixelsPerSec.value = clamp(trackViewport / targetDur, MIN_PX_PER_SEC, MAX_PX_PER_SEC);
  scrollLeftPx.value = 0;
  syncScrollbarEl();
  scheduleDraw();
}

function chooseTickStep(pxPerSec: number): { major: number; minor: number } {
  if (pxPerSec >= 90) {
    return { major: 1, minor: 0.25 };
  }
  if (pxPerSec >= 45) {
    return { major: 2, minor: 0.5 };
  }
  if (pxPerSec >= 22) {
    return { major: 5, minor: 1 };
  }
  if (pxPerSec >= 12) {
    return { major: 10, minor: 2 };
  }
  return { major: 30, minor: 5 };
}

function formatRulerTime(sec: number): string {
  const total = Math.max(0, Math.round(sec));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

function drawRoundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const radius = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + radius, y);
  ctx.lineTo(x + w - radius, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + radius);
  ctx.lineTo(x + w, y + h - radius);
  ctx.quadraticCurveTo(x + w, y + h, x + w - radius, y + h);
  ctx.lineTo(x + radius, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - radius);
  ctx.lineTo(x, y + radius);
  ctx.quadraticCurveTo(x, y, x + radius, y);
  ctx.closePath();
}

function getOrLoadThumbImage(url: string): HTMLImageElement | null {
  if (!url || failedImageUrls.has(url)) {
    return null;
  }
  const cached = imageCache.get(url);
  if (cached) {
    return cached.complete && cached.naturalWidth > 0 ? cached : null;
  }
  const img = new Image();
  img.onload = () => {
    scheduleDraw();
  };
  img.onerror = () => {
    failedImageUrls.add(url);
    imageCache.delete(url);
  };
  img.src = url;
  imageCache.set(url, img);
  return null;
}

function drawTracksAndGutter(ctx: CanvasRenderingContext2D, width: number): void {
  ctx.fillStyle = COLOR_BG;
  ctx.fillRect(0, 0, width, CANVAS_HEIGHT);

  // Track backgrounds
  ctx.fillStyle = '#09101c';
  ctx.fillRect(LABEL_WIDTH, 0, width - LABEL_WIDTH, RULER_HEIGHT);

  ctx.fillStyle = COLOR_TRACK_ALT;
  ctx.fillRect(LABEL_WIDTH, SHORTS_Y, width - LABEL_WIDTH, SHORTS_H);

  ctx.fillStyle = COLOR_TRACK_WELL;
  ctx.fillRect(LABEL_WIDTH, VISUALS_Y, width - LABEL_WIDTH, VISUALS_H);

  ctx.fillStyle = COLOR_TRACK_ALT;
  ctx.fillRect(LABEL_WIDTH, VOICEOVER_Y, width - LABEL_WIDTH, VOICEOVER_H);

  ctx.fillStyle = COLOR_TRACK_WELL;
  ctx.fillRect(LABEL_WIDTH, MUSIC_Y, width - LABEL_WIDTH, MUSIC_H);

  // Horizontal separators
  ctx.strokeStyle = COLOR_BORDER;
  ctx.lineWidth = 1;
  for (const y of [SHORTS_Y, VISUALS_Y, VOICEOVER_Y, MUSIC_Y]) {
    ctx.beginPath();
    ctx.moveTo(0, y + 0.5);
    ctx.lineTo(width, y + 0.5);
    ctx.stroke();
  }
}

function drawGutterLabels(ctx: CanvasRenderingContext2D): void {
  ctx.fillStyle = COLOR_GUTTER;
  ctx.fillRect(0, 0, LABEL_WIDTH, CANVAS_HEIGHT);

  ctx.strokeStyle = COLOR_BORDER;
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.moveTo(LABEL_WIDTH - 0.5, 0);
  ctx.lineTo(LABEL_WIDTH - 0.5, CANVAS_HEIGHT);
  ctx.stroke();

  const rows: Array<{ label: string; y: number; h: number; color: string }> = [
    { label: t('timeline.trackShorts'), y: SHORTS_Y, h: SHORTS_H, color: COLOR_ACCENT },
    { label: t('timeline.trackVisuals'), y: VISUALS_Y, h: VISUALS_H, color: COLOR_PRIMARY },
    { label: t('timeline.trackVoiceover'), y: VOICEOVER_Y, h: VOICEOVER_H, color: '#34d399' },
    { label: t('timeline.trackMusic'), y: MUSIC_Y, h: MUSIC_H, color: '#c084fc' },
  ];

  ctx.font = '600 10px ui-sans-serif, system-ui, sans-serif';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'middle';

  for (const row of rows) {
    ctx.fillStyle = row.color;
    ctx.fillRect(8, row.y + row.h / 2 - 4, 3, 8);
    ctx.fillStyle = COLOR_MUTED;
    ctx.fillText(row.label, 16, row.y + row.h / 2, LABEL_WIDTH - 22);
  }
}

function drawRuler(ctx: CanvasRenderingContext2D, width: number): void {
  const startSec = Math.max(0, Math.floor(canvasXToTime(LABEL_WIDTH)));
  const endSec = Math.ceil(canvasXToTime(width));
  const { major, minor } = chooseTickStep(pixelsPerSec.value);

  ctx.save();
  ctx.beginPath();
  ctx.rect(LABEL_WIDTH, 0, width - LABEL_WIDTH, CANVAS_HEIGHT);
  ctx.clip();

  // Minor ticks
  ctx.strokeStyle = 'rgba(148, 163, 184, 0.16)';
  ctx.lineWidth = 1;
  const firstMinor = Math.floor(startSec / minor) * minor;
  for (let sec = firstMinor; sec <= endSec; sec += minor) {
    const x = Math.round(timeToCanvasX(sec)) + 0.5;
    if (x < LABEL_WIDTH) {
      continue;
    }
    ctx.beginPath();
    ctx.moveTo(x, RULER_HEIGHT - 5);
    ctx.lineTo(x, RULER_HEIGHT);
    ctx.stroke();
  }

  // Major ticks + labels
  ctx.font = '500 10px ui-monospace, SFMono-Regular, Menlo, monospace';
  ctx.textAlign = 'left';
  ctx.textBaseline = 'top';
  const firstMajor = Math.floor(startSec / major) * major;
  for (let sec = firstMajor; sec <= endSec; sec += major) {
    const x = Math.round(timeToCanvasX(sec)) + 0.5;
    if (x < LABEL_WIDTH - 20) {
      continue;
    }
    ctx.strokeStyle = 'rgba(148, 163, 184, 0.38)';
    ctx.beginPath();
    ctx.moveTo(x, RULER_HEIGHT - 9);
    ctx.lineTo(x, RULER_HEIGHT);
    ctx.stroke();

    ctx.fillStyle = COLOR_MUTED;
    ctx.fillText(formatRulerTime(sec), x + 3, 4);
  }

  // Whisper chapter pause pins on ruler
  const pauses = store.transcript?.chapter_pauses ?? [];
  for (const pause of pauses) {
    const px = Math.round(timeToCanvasX(pause.suggested_anchor_sec)) + 0.5;
    if (px < LABEL_WIDTH || px > width) {
      continue;
    }
    ctx.fillStyle = COLOR_ACCENT;
    ctx.beginPath();
    ctx.arc(px, RULER_HEIGHT - 3, 2.5, 0, Math.PI * 2);
    ctx.fill();
  }

  ctx.restore();
}

function drawShortsTrack(ctx: CanvasRenderingContext2D, width: number): void {
  const shorts = store.storyboard?.shorts ?? [];
  if (shorts.length === 0) {
    return;
  }

  ctx.save();
  ctx.beginPath();
  ctx.rect(LABEL_WIDTH, SHORTS_Y, width - LABEL_WIDTH, SHORTS_H);
  ctx.clip();

  ctx.font = '600 10px ui-sans-serif, system-ui, sans-serif';
  ctx.textBaseline = 'middle';
  ctx.textAlign = 'left';

  for (const short of shorts) {
    const x1 = timeToCanvasX(short.start_sec);
    const x2 = timeToCanvasX(short.end_sec);
    const w = Math.max(16, x2 - x1);
    if (x1 + w < LABEL_WIDTH || x1 > width) {
      continue;
    }

    const isSelected = store.selectedShortName === short.name;
    drawRoundedRect(ctx, x1, SHORTS_Y + 4, w, SHORTS_H - 8, 5);
    ctx.fillStyle = isSelected ? COLOR_ACCENT_FILL_SEL : COLOR_ACCENT_FILL;
    ctx.fill();
    ctx.lineWidth = isSelected ? 1.5 : 1;
    ctx.strokeStyle = isSelected ? COLOR_ACCENT : 'rgba(251, 191, 36, 0.55)';
    ctx.stroke();

    // Left / right resize handle indicators
    ctx.fillStyle = COLOR_ACCENT;
    ctx.fillRect(x1 + 1, SHORTS_Y + 6, 3, SHORTS_H - 12);
    ctx.fillRect(x1 + w - 4, SHORTS_Y + 6, 3, SHORTS_H - 12);

    if (w > 40) {
      ctx.fillStyle = isSelected ? '#fef3c7' : COLOR_ACCENT;
      ctx.fillText(short.name, x1 + 8, SHORTS_Y + SHORTS_H / 2, w - 16);
    }
  }

  ctx.restore();
}

function drawVisualsTrack(ctx: CanvasRenderingContext2D, width: number): void {
  const spans = store.segmentSpans;
  ctx.save();
  ctx.beginPath();
  ctx.rect(LABEL_WIDTH, VISUALS_Y, width - LABEL_WIDTH, VISUALS_H);
  ctx.clip();

  const blockY = VISUALS_Y + 5;
  const blockH = VISUALS_H - 10;

  for (const span of spans) {
    const rawX = timeToCanvasX(span.startSec);
    const rawW = span.durationSec * pixelsPerSec.value;
    const w = Math.max(12, rawW - 2);
    if (rawX + w < LABEL_WIDTH || rawX > width) {
      continue;
    }

    const isClip = span.segment.type === 'clip';
    const isSelected = store.selectedSegmentId === span.segment.id;
    const isBeingReordered =
      dragState.kind === 'reorder-segment' &&
      dragState.started &&
      dragState.segmentId === span.segment.id;

    ctx.save();
    if (isBeingReordered) {
      ctx.globalAlpha = 0.45;
    }

    drawRoundedRect(ctx, rawX + 1, blockY, w, blockH, 7);
    ctx.save();
    ctx.clip();

    // Fill base
    ctx.fillStyle = isClip
      ? isSelected
        ? COLOR_PRIMARY_FILL_SEL
        : COLOR_PRIMARY_FILL
      : isSelected
        ? COLOR_ACCENT_FILL_SEL
        : COLOR_ACCENT_FILL;
    ctx.fillRect(rawX + 1, blockY, w, blockH);

    // Optional thumbnail strip inside segment block
    const thumbUrl = store.thumbnailsByPath[span.segment.path];
    if (thumbUrl) {
      const img = getOrLoadThumbImage(thumbUrl);
      if (img) {
        const aspect = img.naturalWidth / Math.max(1, img.naturalHeight);
        const tileW = Math.max(48, Math.round(blockH * aspect));
        const maxTiles = Math.min(8, Math.ceil(w / tileW));
        for (let tIdx = 0; tIdx < maxTiles; tIdx += 1) {
          const drawX = rawX + 1 + tIdx * tileW;
          if (drawX + tileW < LABEL_WIDTH || drawX > width) {
            continue;
          }
          ctx.drawImage(img, drawX, blockY, tileW, blockH);
        }
        // Dark gradient scrim for crisp badge/label contrast
        const scrim = ctx.createLinearGradient(0, blockY, 0, blockY + blockH);
        scrim.addColorStop(0, 'rgba(7, 12, 20, 0.72)');
        scrim.addColorStop(0.55, 'rgba(7, 12, 20, 0.45)');
        scrim.addColorStop(1, 'rgba(7, 12, 20, 0.80)');
        ctx.fillStyle = scrim;
        ctx.fillRect(rawX + 1, blockY, w, blockH);
      }
    }

    // Labels & micro-badges
    if (w > 38) {
      const badgeText = isClip ? t('timeline.clipBadge') : t('timeline.imageBadge');
      ctx.font = '700 9px ui-sans-serif, system-ui, sans-serif';
      ctx.textAlign = 'left';
      ctx.textBaseline = 'top';
      ctx.fillStyle = isClip ? COLOR_PRIMARY : COLOR_ACCENT;
      ctx.fillText(badgeText, rawX + 7, blockY + 6);

      if (w > 78) {
        ctx.font = '500 9px ui-monospace, SFMono-Regular, Menlo, monospace';
        ctx.textAlign = 'right';
        ctx.fillStyle = 'rgba(226, 232, 240, 0.82)';
        ctx.fillText(`${span.durationSec.toFixed(1)}s`, rawX + w - 7, blockY + 6);
      }

      ctx.font = '600 11px ui-sans-serif, system-ui, sans-serif';
      ctx.textAlign = 'left';
      ctx.textBaseline = 'middle';
      ctx.fillStyle = COLOR_TEXT;
      ctx.fillText(
        span.segment.label || span.segment.id,
        rawX + 7,
        blockY + blockH / 2 + 2,
        w - 14,
      );

      if (w > 64) {
        const metaParts: string[] = [];
        if (span.segment.type === 'clip') {
          if (Math.abs(span.segment.speed - 1) > 0.01) {
            metaParts.push(`${span.segment.speed.toFixed(2).replace(/\.?0+$/, '')}x`);
          }
          if (span.segment.loop) {
            metaParts.push(t('timeline.loopBadge'));
          }
        } else if (span.segment.zoom === 'in') {
          metaParts.push(t('timeline.zoomInBadge'));
        } else if (span.segment.zoom === 'out') {
          metaParts.push(t('timeline.zoomOutBadge'));
        }

        if (metaParts.length > 0) {
          ctx.font = '700 9px ui-monospace, SFMono-Regular, Menlo, monospace';
          ctx.textBaseline = 'bottom';
          ctx.fillStyle = isClip ? '#a5f3fc' : '#fde68a';
          ctx.fillText(metaParts.join(' · '), rawX + 7, blockY + blockH - 5, w - 14);
        }
      }
    }

    ctx.restore();

    // Border & right-edge trim handle
    drawRoundedRect(ctx, rawX + 1, blockY, w, blockH, 7);
    ctx.lineWidth = isSelected ? 2 : 1;
    ctx.strokeStyle = isSelected
      ? isClip
        ? COLOR_PRIMARY
        : COLOR_ACCENT
      : isClip
        ? 'rgba(34, 211, 238, 0.45)'
        : 'rgba(251, 191, 36, 0.45)';
    ctx.stroke();

    // Right edge trim grip
    if (w >= 24) {
      ctx.fillStyle = isSelected ? '#ffffff' : isClip ? COLOR_PRIMARY : COLOR_ACCENT;
      ctx.globalAlpha = isSelected ? 0.9 : 0.45;
      ctx.fillRect(rawX + w - 4, blockY + blockH / 2 - 10, 2, 20);
      ctx.globalAlpha = 1;
    }

    ctx.restore();
  }

  // Insertion indicator during drag-reorder
  if (dragState.kind === 'reorder-segment' && dragState.started) {
    const targetIdx = dragState.targetIndex;
    const insertSpan = spans[targetIdx];
    const insertSec =
      insertSpan !== undefined
        ? targetIdx > dragState.fromIndex
          ? insertSpan.endSec
          : insertSpan.startSec
        : (spans[spans.length - 1]?.endSec ?? 0);
    const ix = Math.round(timeToCanvasX(insertSec)) + 0.5;
    if (ix >= LABEL_WIDTH && ix <= width) {
      ctx.strokeStyle = COLOR_PRIMARY;
      ctx.lineWidth = 3;
      ctx.beginPath();
      ctx.moveTo(ix, blockY - 2);
      ctx.lineTo(ix, blockY + blockH + 2);
      ctx.stroke();
    }
  }

  ctx.restore();
}

function drawVoiceoverTrack(ctx: CanvasRenderingContext2D, width: number): void {
  ctx.save();
  ctx.beginPath();
  ctx.rect(LABEL_WIDTH, VOICEOVER_Y, width - LABEL_WIDTH, VOICEOVER_H);
  ctx.clip();

  const voPath = store.storyboard?.voiceover.path.trim() ?? '';
  const peaks = voPath ? store.audioPeaksByPath[voPath] : undefined;
  const midY = VOICEOVER_Y + VOICEOVER_H / 2;
  const maxAmp = VOICEOVER_H / 2 - 5;

  // Whisper speech region shading
  const transcriptSegs = store.transcript?.segments ?? [];
  ctx.fillStyle = COLOR_VO_SPEECH;
  for (const seg of transcriptSegs) {
    if (seg.excluded || seg.endSecs <= seg.startSecs) {
      continue;
    }
    const x1 = timeToCanvasX(seg.startSecs);
    const x2 = timeToCanvasX(seg.endSecs);
    if (x2 < LABEL_WIDTH || x1 > width) {
      continue;
    }
    ctx.fillRect(x1, VOICEOVER_Y + 2, Math.max(1, x2 - x1), VOICEOVER_H - 4);
  }

  if (peaks && peaks.values.length > 0 && peaks.peaksPerSec > 0) {
    ctx.fillStyle = COLOR_VO_WAVE;
    const stepPx = 2;
    const startX = LABEL_WIDTH;
    for (let x = startX; x < width; x += stepPx) {
      const sec = canvasXToTime(x);
      if (sec > peaks.durationSecs) {
        break;
      }
      const bucketStart = Math.floor(sec * peaks.peaksPerSec);
      const bucketEnd = Math.max(
        bucketStart + 1,
        Math.ceil(
          ((x + stepPx - LABEL_WIDTH + scrollLeftPx.value) / pixelsPerSec.value) *
            peaks.peaksPerSec,
        ),
      );
      let peak = 0;
      for (let i = bucketStart; i < bucketEnd && i < peaks.values.length; i += 1) {
        const val = peaks.values[i] ?? 0;
        if (val > peak) {
          peak = val;
        }
      }
      const halfH = Math.max(1, peak * maxAmp);
      ctx.fillRect(x, midY - halfH, 1.5, halfH * 2);
    }
  } else {
    ctx.strokeStyle = 'rgba(52, 211, 153, 0.22)';
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.moveTo(LABEL_WIDTH, midY + 0.5);
    ctx.lineTo(width, midY + 0.5);
    ctx.stroke();
    ctx.setLineDash([]);
  }

  // Whisper chapter pause vertical markers
  const pauses = store.transcript?.chapter_pauses ?? [];
  ctx.strokeStyle = 'rgba(251, 191, 36, 0.65)';
  ctx.lineWidth = 1;
  ctx.setLineDash([3, 3]);
  for (const pause of pauses) {
    const px = Math.round(timeToCanvasX(pause.suggested_anchor_sec)) + 0.5;
    if (px < LABEL_WIDTH || px > width) {
      continue;
    }
    ctx.beginPath();
    ctx.moveTo(px, VOICEOVER_Y);
    ctx.lineTo(px, VOICEOVER_Y + VOICEOVER_H);
    ctx.stroke();
  }
  ctx.setLineDash([]);

  ctx.restore();
}

function drawMusicTrack(ctx: CanvasRenderingContext2D, width: number): void {
  ctx.save();
  ctx.beginPath();
  ctx.rect(LABEL_WIDTH, MUSIC_Y, width - LABEL_WIDTH, MUSIC_H);
  ctx.clip();

  const sb = store.storyboard;
  const musicPath = sb?.music.path.trim() ?? '';
  const peaks = musicPath ? store.audioPeaksByPath[musicPath] : undefined;
  const musicEnabled = Boolean(sb?.music.enabled);
  const midY = MUSIC_Y + MUSIC_H / 2;
  const maxAmp = MUSIC_H / 2 - 5;
  const totalDur = store.totalDurationSec;

  if (peaks && peaks.values.length > 0 && peaks.peaksPerSec > 0 && peaks.durationSecs > 0) {
    ctx.fillStyle = musicEnabled ? COLOR_MUSIC_WAVE : COLOR_MUSIC_WAVE_OFF;
    const stepPx = 2;
    for (let x = LABEL_WIDTH; x < width; x += stepPx) {
      const timelineSec = canvasXToTime(x);
      if (totalDur > 0 && timelineSec > totalDur) {
        break;
      }
      // Loop music waveform seamlessly across total episode duration
      const localSec = timelineSec % peaks.durationSecs;
      const bucketIdx = Math.min(
        peaks.values.length - 1,
        Math.max(0, Math.floor(localSec * peaks.peaksPerSec)),
      );
      const peak = peaks.values[bucketIdx] ?? 0;
      const halfH = Math.max(1, peak * maxAmp);
      ctx.fillRect(x, midY - halfH, 1.5, halfH * 2);
    }
  } else {
    ctx.strokeStyle = 'rgba(192, 132, 252, 0.2)';
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.moveTo(LABEL_WIDTH, midY + 0.5);
    ctx.lineTo(width, midY + 0.5);
    ctx.stroke();
    ctx.setLineDash([]);
  }

  // Auto-ducking envelope curve overlay (matching PreCut)
  if (sb && musicEnabled && totalDur > 0) {
    const speechIntervals = (store.transcript?.segments ?? [])
      .filter((seg) => !seg.excluded && seg.endSecs > seg.startSecs)
      .map((seg) => ({ startSec: seg.startSecs, endSec: seg.endSecs }));
    const keyframes = computeLiveDuckingKeyframes(speechIntervals, sb.music.ducking, totalDur);
    if (keyframes.length > 0) {
      ctx.strokeStyle = COLOR_DUCK_CURVE;
      ctx.lineWidth = 1.75;
      ctx.beginPath();
      const topY = MUSIC_Y + 6;
      const bottomY = MUSIC_Y + MUSIC_H - 6;
      const startSec = Math.max(0, canvasXToTime(LABEL_WIDTH));
      const endSec = Math.min(totalDur, canvasXToTime(width));
      const sampleStep = Math.max(0.05, 3 / pixelsPerSec.value);
      let first = true;
      for (let sec = startSec; sec <= endSec; sec += sampleStep) {
        const gain = evaluateDuckingGainLinear(keyframes, sec);
        const y = bottomY - gain * (bottomY - topY);
        const x = timeToCanvasX(sec);
        if (first) {
          ctx.moveTo(x, y);
          first = false;
        } else {
          ctx.lineTo(x, y);
        }
      }
      ctx.stroke();
    }
  }

  ctx.restore();
}

function drawSnapGuide(ctx: CanvasRenderingContext2D, width: number): void {
  if (activeSnapTimeSec.value === null) {
    return;
  }
  const sx = Math.round(timeToCanvasX(activeSnapTimeSec.value)) + 0.5;
  if (sx < LABEL_WIDTH || sx > width) {
    return;
  }
  ctx.save();
  ctx.strokeStyle = COLOR_SNAP;
  ctx.lineWidth = 1.5;
  ctx.setLineDash([4, 3]);
  ctx.beginPath();
  ctx.moveTo(sx, 0);
  ctx.lineTo(sx, CANVAS_HEIGHT);
  ctx.stroke();
  ctx.setLineDash([]);
  ctx.restore();
}

function drawPlayhead(ctx: CanvasRenderingContext2D, width: number): void {
  const rawX = timeToCanvasX(store.currentTimeSec);
  if (rawX < LABEL_WIDTH - 6 || rawX > width + 6) {
    return;
  }
  // Mathematical sub-pixel centering: vertical line and triangle share exact `cx`.
  const cx = Math.round(rawX) + 0.5;

  ctx.save();
  ctx.strokeStyle = COLOR_PRIMARY;
  ctx.lineWidth = 2;
  ctx.shadowColor = COLOR_PRIMARY;
  ctx.shadowBlur = 8;
  ctx.beginPath();
  ctx.moveTo(cx, 0);
  ctx.lineTo(cx, CANVAS_HEIGHT);
  ctx.stroke();

  // Perfectly centered top marker triangle (no clipping, apex dead-center on line)
  ctx.shadowBlur = 0;
  ctx.fillStyle = COLOR_PRIMARY;
  ctx.beginPath();
  ctx.moveTo(cx - 6, 0);
  ctx.lineTo(cx + 6, 0);
  ctx.lineTo(cx, 8);
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

function drawCanvas(): void {
  const canvas = canvasRef.value;
  if (!canvas) {
    return;
  }
  const ctx = canvas.getContext('2d');
  if (!ctx) {
    return;
  }

  const width = Math.max(LABEL_WIDTH + 60, viewportWidth.value);
  const dpr = typeof window !== 'undefined' ? Math.max(1, window.devicePixelRatio || 1) : 1;
  const targetW = Math.round(width * dpr);
  const targetH = Math.round(CANVAS_HEIGHT * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  drawTracksAndGutter(ctx, width);
  drawRuler(ctx, width);
  drawShortsTrack(ctx, width);
  drawVisualsTrack(ctx, width);
  drawVoiceoverTrack(ctx, width);
  drawMusicTrack(ctx, width);
  drawSnapGuide(ctx, width);
  drawGutterLabels(ctx);
  drawPlayhead(ctx, width);
}

function scheduleDraw(): void {
  if (rafDrawId !== null) {
    return;
  }
  rafDrawId = requestAnimationFrame(() => {
    rafDrawId = null;
    drawCanvas();
  });
}

function findShortHit(
  x: number,
  y: number,
): { index: number; short: ShortSpec; edge: 'left' | 'right' | 'body' } | null {
  if (y < SHORTS_Y || y > SHORTS_Y + SHORTS_H || x < LABEL_WIDTH) {
    return null;
  }
  const shorts = store.storyboard?.shorts ?? [];
  for (let i = shorts.length - 1; i >= 0; i -= 1) {
    const short = shorts[i];
    if (!short) {
      continue;
    }
    const x1 = timeToCanvasX(short.start_sec);
    const x2 = timeToCanvasX(short.end_sec);
    const w = Math.max(16, x2 - x1);
    if (x >= x1 - 3 && x <= x1 + w + 3) {
      if (Math.abs(x - x1) <= EDGE_HIT_PX) {
        return { index: i, short, edge: 'left' };
      }
      if (Math.abs(x - (x1 + w)) <= EDGE_HIT_PX) {
        return { index: i, short, edge: 'right' };
      }
      return { index: i, short, edge: 'body' };
    }
  }
  return null;
}

function findSegmentHit(
  x: number,
  y: number,
): { span: SegmentSpan; edge: 'right' | 'body' } | null {
  if (y < VISUALS_Y || y > VISUALS_Y + VISUALS_H || x < LABEL_WIDTH) {
    return null;
  }
  for (const span of store.segmentSpans) {
    const x1 = timeToCanvasX(span.startSec);
    const w = Math.max(12, span.durationSec * pixelsPerSec.value - 2);
    if (x >= x1 && x <= x1 + w + 2) {
      if (x >= x1 + w - EDGE_HIT_PX) {
        return { span, edge: 'right' };
      }
      return { span, edge: 'body' };
    }
  }
  return null;
}

function getLocalCoords(event: PointerEvent | WheelEvent): { x: number; y: number } {
  const canvas = canvasRef.value;
  if (!canvas) {
    return { x: 0, y: 0 };
  }
  const rect = canvas.getBoundingClientRect();
  return {
    x: event.clientX - rect.left,
    y: event.clientY - rect.top,
  };
}

function handlePointerDown(event: PointerEvent): void {
  if (event.button !== 0) {
    return;
  }
  const { x, y } = getLocalCoords(event);
  if (x < LABEL_WIDTH) {
    return;
  }

  (event.currentTarget as HTMLElement | null)?.setPointerCapture?.(event.pointerId);

  // 1. Shorts bracket hit-testing
  const shortHit = findShortHit(x, y);
  if (shortHit) {
    store.selectedShortName = shortHit.short.name;
    store.inspectorTab = 'shorts';
    if (shortHit.edge === 'left' || shortHit.edge === 'right') {
      dragState = {
        kind: 'resize-short',
        shortIndex: shortHit.index,
        edge: shortHit.edge,
        origStartSec: shortHit.short.start_sec,
        origEndSec: shortHit.short.end_sec,
      };
      return;
    }
    store.seekTo(shortHit.short.start_sec);
    scheduleDraw();
    return;
  }

  // 2. Visual segment hit-testing (trim or reorder)
  const segHit = findSegmentHit(x, y);
  if (segHit) {
    store.selectedSegmentId = segHit.span.segment.id;
    store.inspectorTab = 'segment';
    if (segHit.edge === 'right') {
      dragState = {
        kind: 'trim-segment',
        segmentId: segHit.span.segment.id,
        startSec: segHit.span.startSec,
        startX: x,
        origDurationSec: segHit.span.durationSec,
      };
      return;
    }
    dragState = {
      kind: 'reorder-segment',
      fromIndex: segHit.span.index,
      segmentId: segHit.span.segment.id,
      label: segHit.span.segment.label || segHit.span.segment.id,
      startX: x,
      currentX: x,
      started: false,
      targetIndex: segHit.span.index,
    };
    scheduleDraw();
    return;
  }

  // 3. Otherwise scrub playhead
  dragState = { kind: 'scrub' };
  store.seekTo(canvasXToTime(x));
  scheduleDraw();
}

function handlePointerMove(event: PointerEvent): void {
  const { x, y } = getLocalCoords(event);

  if (dragState.kind === 'none') {
    const shortHit = findShortHit(x, y);
    if (shortHit) {
      cursorStyle.value = shortHit.edge === 'body' ? 'pointer' : 'ew-resize';
      return;
    }
    const segHit = findSegmentHit(x, y);
    if (segHit) {
      cursorStyle.value = segHit.edge === 'right' ? 'ew-resize' : 'grab';
      return;
    }
    cursorStyle.value = y <= RULER_HEIGHT && x >= LABEL_WIDTH ? 'ew-resize' : 'default';
    return;
  }

  if (dragState.kind === 'scrub') {
    store.seekTo(canvasXToTime(Math.max(LABEL_WIDTH, x)));
    scheduleDraw();
    return;
  }

  if (dragState.kind === 'trim-segment') {
    const deltaSec = (x - dragState.startX) / pixelsPerSec.value;
    const rawEnd =
      dragState.startSec + Math.max(MIN_SEGMENT_SEC, dragState.origDurationSec + deltaSec);
    const targets = collectSnapTargets({
      spans: store.segmentSpans,
      playheadSec: store.currentTimeSec,
      chapterPauses: store.transcript?.chapter_pauses ?? [],
      shorts: store.storyboard?.shorts ?? [],
      excludeSegmentId: dragState.segmentId,
    });
    const snapped = applySnap(rawEnd, targets, pixelsPerSec.value, 10, event.altKey);
    activeSnapTimeSec.value = snapped.snapped ? snapped.snappedSec : null;
    const newDuration = Math.max(MIN_SEGMENT_SEC, snapped.snappedSec - dragState.startSec);
    store.trimSegmentDuration(dragState.segmentId, newDuration);
    scheduleDraw();
    return;
  }

  if (dragState.kind === 'resize-short') {
    const rawTime = canvasXToTime(Math.max(LABEL_WIDTH, x));
    const targets = collectSnapTargets({
      spans: store.segmentSpans,
      playheadSec: store.currentTimeSec,
      chapterPauses: store.transcript?.chapter_pauses ?? [],
      shorts: store.storyboard?.shorts ?? [],
      excludeShortIndex: dragState.shortIndex,
    });
    const snapped = applySnap(rawTime, targets, pixelsPerSec.value, 10, event.altKey);
    activeSnapTimeSec.value = snapped.snapped ? snapped.snappedSec : null;

    if (dragState.edge === 'left') {
      const nextStart = clamp(
        snapped.snappedSec,
        0,
        Math.max(0, dragState.origEndSec - MIN_SHORT_SEC),
      );
      store.resizeShortRange(dragState.shortIndex, nextStart, dragState.origEndSec);
    } else {
      const nextEnd = Math.max(dragState.origStartSec + MIN_SHORT_SEC, snapped.snappedSec);
      store.resizeShortRange(dragState.shortIndex, dragState.origStartSec, nextEnd);
    }
    scheduleDraw();
    return;
  }

  if (dragState.kind === 'reorder-segment') {
    dragState.currentX = x;
    if (!dragState.started && Math.abs(x - dragState.startX) >= DRAG_THRESHOLD_PX) {
      dragState.started = true;
      cursorStyle.value = 'grabbing';
    }
    if (dragState.started) {
      const dropTime = canvasXToTime(Math.max(LABEL_WIDTH, x));
      let nextIdx = store.segmentSpans.length - 1;
      for (const span of store.segmentSpans) {
        if (dropTime < span.startSec + span.durationSec / 2) {
          nextIdx = span.index;
          break;
        }
      }
      dragState.targetIndex = Math.max(0, nextIdx);
      scheduleDraw();
    }
  }
}

function handlePointerUp(): void {
  const prev = dragState;
  dragState = { kind: 'none' };
  activeSnapTimeSec.value = null;
  cursorStyle.value = 'default';

  if (prev.kind === 'trim-segment' || prev.kind === 'resize-short') {
    store.scheduleAutoSave();
  } else if (prev.kind === 'reorder-segment') {
    if (prev.started && prev.fromIndex !== prev.targetIndex) {
      store.reorderSegments(prev.fromIndex, prev.targetIndex);
      store.scheduleAutoSave();
    } else if (!prev.started) {
      const span = store.segmentSpans.find((s) => s.segment.id === prev.segmentId);
      if (span) {
        store.seekTo(span.startSec);
      }
    }
  }

  scheduleDraw();
}

function handleWheel(event: WheelEvent): void {
  if (event.ctrlKey || event.metaKey) {
    event.preventDefault();
    const { x } = getLocalCoords(event);
    const factor = event.deltaY < 0 ? 1.15 : 0.87;
    zoomAt(Math.max(LABEL_WIDTH, x), factor);
    return;
  }

  const delta = Math.abs(event.deltaX) > Math.abs(event.deltaY) ? event.deltaX : event.deltaY;
  if (delta !== 0) {
    event.preventDefault();
    setScrollLeft(scrollLeftPx.value + delta);
  }
}

function requestMediaAssets(): void {
  const sb = store.storyboard;
  if (!sb || !store.episodeDir) {
    return;
  }
  if (sb.voiceover.path.trim().length > 0) {
    void store.loadAudioPeaks(sb.voiceover.path);
  }
  if (sb.music.path.trim().length > 0) {
    void store.loadAudioPeaks(sb.music.path);
  }
  for (const seg of sb.segments) {
    if (seg.path.trim().length > 0) {
      void store.loadAssetThumbnail(seg.path);
    }
  }
}

// Auto-follow playhead while playing
watch(
  () => store.currentTimeSec,
  (sec) => {
    if (store.isPlaying && dragState.kind === 'none') {
      const px = timeToCanvasX(sec);
      const rightEdge = viewportWidth.value - 48;
      if (px > rightEdge) {
        setScrollLeft(
          sec * pixelsPerSec.value - Math.max(80, (viewportWidth.value - LABEL_WIDTH) * 0.25),
        );
      } else if (px < LABEL_WIDTH) {
        setScrollLeft(Math.max(0, sec * pixelsPerSec.value - 40));
      }
    }
    scheduleDraw();
  },
);

watch(
  () => [
    store.storyboard?.segments,
    store.storyboard?.shorts,
    store.storyboard?.music.enabled,
    store.storyboard?.music.gain_db,
    store.storyboard?.music.ducking.enabled,
    store.storyboard?.music.ducking.duck_db,
    store.storyboard?.music.ducking.lead_in_sec,
    store.storyboard?.music.ducking.tail_out_sec,
    store.storyboard?.music.ducking.ramp_sec,
    store.storyboard?.music.ducking.min_gap_bridge_sec,
    store.selectedSegmentId,
    store.selectedShortName,
    store.transcript?.segments.length,
    store.transcript?.chapter_pauses.length,
    store.audioPeaksByPath,
    store.thumbnailsByPath,
  ],
  () => {
    requestMediaAssets();
    scheduleDraw();
  },
  { deep: true },
);

watch(
  () => store.episodeDir,
  () => {
    imageCache.clear();
    failedImageUrls.clear();
    requestMediaAssets();
    zoomToFit();
  },
);

onMounted(() => {
  if (containerRef.value) {
    viewportWidth.value = containerRef.value.clientWidth || 900;
    resizeObserver = new ResizeObserver((entries) => {
      for (const entry of entries) {
        if (entry.contentRect.width > 0) {
          viewportWidth.value = entry.contentRect.width;
          scrollLeftPx.value = clamp(scrollLeftPx.value, 0, maxScrollLeft.value);
          scheduleDraw();
        }
      }
    });
    resizeObserver.observe(containerRef.value);
  }
  requestMediaAssets();
  scheduleDraw();
});

onUnmounted(() => {
  resizeObserver?.disconnect();
  if (rafDrawId !== null) {
    cancelAnimationFrame(rafDrawId);
    rafDrawId = null;
  }
});

defineExpose({
  zoomIn,
  zoomOut,
  zoomToFit,
  zoomPercent,
});
</script>

<template>
  <div ref="containerRef" class="relative flex h-full w-full flex-col overflow-hidden bg-[#070c14]">
    <canvas
      ref="canvasRef"
      class="block w-full shrink-0 touch-none"
      :style="{ height: `${CANVAS_HEIGHT}px`, cursor: cursorStyle }"
      @pointerdown="handlePointerDown"
      @pointermove="handlePointerMove"
      @pointerup="handlePointerUp"
      @pointercancel="handlePointerUp"
      @wheel="handleWheel"
    />

    <!-- Native thin horizontal scrollbar synced with canvas pan -->
    <div
      ref="scrollbarRef"
      class="studio-scroll h-2.5 w-full shrink-0 overflow-x-auto overflow-y-hidden border-t border-base-content/10 bg-[#050910]"
      @scroll="handleScrollbarScroll"
    >
      <div class="h-px" :style="{ width: `${totalScrollWidthPx}px` }" />
    </div>
  </div>
</template>
