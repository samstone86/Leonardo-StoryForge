<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import {
  AlertTriangle,
  AudioLines,
  FileText,
  Film,
  Image as ImageIcon,
  Monitor,
  Pause,
  Play,
  RotateCcw,
  RotateCw,
  SkipBack,
  SkipForward,
  Smartphone,
  Volume2,
  VolumeX,
  X,
} from 'lucide-vue-next';
import { useI18n } from '@/i18n';
import { toAssetUrl } from '@/services/api';
import {
  PreviewAudioEngine,
  evaluateDuckingGainLinear,
  type SpeechInterval,
} from '@/services/previewAudio';
import { StoryforgePlaybackEngine, type VideoSlotViewState } from '@/services/storyforgePlayback';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import {
  formatTimecode,
  type ClipSegment,
  type ImageSegment,
  type PreviewAspect,
} from '@/types/storyboard';

const { t } = useI18n();
const store = useStoryforgeStore();

const videoARef = ref<HTMLVideoElement | null>(null);
const videoBRef = ref<HTMLVideoElement | null>(null);
const audioMuted = ref<boolean>(false);
const slotViewState = ref<VideoSlotViewState>({
  activeSlot: 0,
  showVideo: false,
  errorMessage: null,
});
const videoErrorDismissed = ref<boolean>(false);

const audioEngine = new PreviewAudioEngine();
const playbackEngine = new StoryforgePlaybackEngine({
  onSlotChange: (state) => {
    slotViewState.value = state;
  },
  onError: (message) => {
    if (message !== null) {
      videoErrorDismissed.value = false;
    }
  },
});

let rafId: number | null = null;
let fallbackStartPerfMs = 0;
let fallbackStartOffsetSec = 0;
let lastShuttleTickMs = 0;
let isInternalClockTick = false;

const activeSpan = computed(() => store.activeSegmentSpan);

const activeClipSegment = computed<ClipSegment | null>(() => {
  const seg = activeSpan.value?.segment;
  return seg && seg.type === 'clip' ? seg : null;
});

const activeImageSegment = computed<ImageSegment | null>(() => {
  const seg = activeSpan.value?.segment;
  return seg && seg.type === 'image' ? seg : null;
});

const activeAssetUrl = computed<string>(() => {
  const seg = activeSpan.value?.segment;
  if (!seg || !store.episodeDir) {
    return '';
  }
  return toAssetUrl(store.episodeDir, seg.path);
});

const voiceoverUrl = computed<string | null>(() => {
  const path = store.storyboard?.voiceover.path.trim() ?? '';
  if (!store.episodeDir || path.length === 0) {
    return null;
  }
  const url = toAssetUrl(store.episodeDir, path);
  return url.length > 0 ? url : null;
});

const musicUrl = computed<string | null>(() => {
  const path = store.storyboard?.music.path.trim() ?? '';
  if (!store.episodeDir || path.length === 0) {
    return null;
  }
  const url = toAssetUrl(store.episodeDir, path);
  return url.length > 0 ? url : null;
});

const speechIntervals = computed<SpeechInterval[]>(() => {
  const segs = store.transcript?.segments ?? [];
  return segs
    .filter((seg) => !seg.excluded && seg.endSecs > seg.startSecs)
    .map((seg) => ({ startSec: seg.startSecs, endSec: seg.endSecs }));
});

const isDuckingNow = computed<boolean>(() => {
  const sb = store.storyboard;
  if (!sb || !sb.music.enabled || !sb.music.ducking.enabled) {
    return false;
  }
  const kfs = audioEngine.getDuckingKeyframes();
  if (kfs.length === 0) {
    return false;
  }
  return evaluateDuckingGainLinear(kfs, store.currentTimeSec) < 0.98;
});

const imageTransform = computed<string>(() => {
  const img = activeImageSegment.value;
  const span = activeSpan.value;
  if (!img || !span) {
    return 'scale(1)';
  }
  const p =
    span.durationSec > 0
      ? Math.min(1, Math.max(0, (store.currentTimeSec - span.startSec) / span.durationSec))
      : 0;
  if (img.zoom === 'in') {
    return `scale(${(1.0 + 0.12 * p).toFixed(4)})`;
  }
  if (img.zoom === 'out') {
    return `scale(${(1.12 - 0.12 * p).toFixed(4)})`;
  }
  return 'scale(1)';
});

const canvasFrameStyle = computed<Record<string, string>>(() => {
  if (store.previewAspect === '9:16') {
    return {
      width: 'min(100cqw, calc(100cqh * 9 / 16))',
      height: 'min(100cqh, calc(100cqw * 16 / 9))',
    };
  }
  return {
    width: 'min(100cqw, calc(100cqh * 16 / 9))',
    height: 'min(100cqh, calc(100cqw * 9 / 16))',
  };
});

const subtitleStyleObj = computed<Record<string, string>>(() => {
  const subs = store.storyboard?.subtitles;
  const fontFamily = subs?.font_name
    ? `"${subs.font_name}", system-ui, sans-serif`
    : 'system-ui, sans-serif';
  const basePx = subs?.font_size ?? 72;
  const scaledRem =
    store.previewAspect === '9:16'
      ? Math.max(1.05, Math.min(2.1, basePx / 44))
      : Math.max(1.1, Math.min(2.4, basePx / 38));
  return {
    fontFamily,
    fontSize: `${scaledRem.toFixed(2)}rem`,
    color: subs?.primary_color ?? '#FFFFFF',
  };
});

const highlightColor = computed<string>(
  () => store.storyboard?.subtitles.highlight_color ?? '#FACC15',
);

const scrubberMax = computed<number>(() => Math.max(store.totalDurationSec, 0.1));

const videoErrorMessage = computed<string | null>(() =>
  videoErrorDismissed.value ? null : slotViewState.value.errorMessage,
);

const showFallbackFrame = computed<boolean>(
  () =>
    !(activeClipSegment.value && activeAssetUrl.value) &&
    !(activeImageSegment.value && activeAssetUrl.value),
);

const shuttleBadgeLabel = computed<string | null>(() => {
  if (store.shuttleRate === 1) {
    return null;
  }
  return `${store.shuttleRate}x`;
});

function resolveSegmentAssetUrl(relativePath: string): string {
  if (!store.episodeDir) {
    return '';
  }
  return toAssetUrl(store.episodeDir, relativePath);
}

function syncVideos(forceSeek: boolean): void {
  playbackEngine.sync({
    timelineSec: store.currentTimeSec,
    spans: store.segmentSpans,
    activeSpan: activeSpan.value,
    resolveAssetUrl: resolveSegmentAssetUrl,
    isPlaying: store.isPlaying,
    shuttleRate: store.shuttleRate,
    audioMuted: audioMuted.value,
    forceSeek,
  });
}

function stopClockLoop(): void {
  if (rafId !== null) {
    cancelAnimationFrame(rafId);
    rafId = null;
  }
}

function tickClock(): void {
  if (!store.isPlaying) {
    stopClockLoop();
    return;
  }

  const nowMs = performance.now();
  const totalDur = store.totalDurationSec;
  let nextSec: number;

  if (store.shuttleRate !== 1) {
    const deltaSec = Math.min(0.1, Math.max(0, (nowMs - lastShuttleTickMs) / 1000));
    lastShuttleTickMs = nowMs;
    nextSec = store.currentTimeSec + deltaSec * store.shuttleRate;

    if (nextSec <= 0 && store.shuttleRate < 0) {
      isInternalClockTick = true;
      store.seekTo(0);
      isInternalClockTick = false;
      store.setPlaying(false);
      syncVideos(true);
      stopClockLoop();
      return;
    }
  } else if (audioEngine.isPlaying()) {
    nextSec = audioEngine.getCurrentTimeSec();
  } else {
    const elapsedSec = Math.max(0, (nowMs - fallbackStartPerfMs) / 1000);
    nextSec = fallbackStartOffsetSec + elapsedSec;
  }

  if (totalDur > 0 && nextSec >= totalDur && store.shuttleRate > 0) {
    isInternalClockTick = true;
    store.seekTo(totalDur);
    isInternalClockTick = false;
    store.setPlaying(false);
    audioEngine.pause();
    syncVideos(true);
    stopClockLoop();
    return;
  }

  isInternalClockTick = true;
  store.seekTo(nextSec);
  isInternalClockTick = false;

  syncVideos(false);
  rafId = requestAnimationFrame(tickClock);
}

async function startPlaybackFrom(fromSec: number): Promise<void> {
  const totalDur = store.totalDurationSec;
  const startAt =
    store.shuttleRate > 0 && totalDur > 0 && fromSec >= totalDur - 0.05 ? 0 : Math.max(0, fromSec);

  if (startAt !== store.currentTimeSec) {
    isInternalClockTick = true;
    store.seekTo(startAt);
    isInternalClockTick = false;
  }

  const nowMs = performance.now();
  fallbackStartOffsetSec = startAt;
  fallbackStartPerfMs = nowMs;
  lastShuttleTickMs = nowMs;

  if (store.shuttleRate === 1) {
    await audioEngine.play(startAt);
  } else {
    audioEngine.pause();
  }

  syncVideos(true);

  stopClockLoop();
  if (store.isPlaying) {
    rafId = requestAnimationFrame(tickClock);
  }
}

async function syncAudioTracks(): Promise<void> {
  const sb = store.storyboard;
  if (!sb) {
    audioEngine.stop();
    return;
  }
  await audioEngine.loadTracks({
    voiceoverUrl: voiceoverUrl.value,
    voiceoverGainDb: sb.voiceover.gain_db,
    musicUrl: musicUrl.value,
    musicEnabled: sb.music.enabled,
    musicGainDb: sb.music.gain_db,
    musicFadeInSec: sb.music.fade_in_sec,
    musicFadeOutSec: sb.music.fade_out_sec,
    ducking: { ...sb.music.ducking },
    speechIntervals: speechIntervals.value,
    totalDurationSec: store.totalDurationSec,
  });
}

function syncAudioMixOnly(): void {
  const sb = store.storyboard;
  if (!sb) {
    return;
  }
  audioEngine.updateMixConfig({
    voiceoverGainDb: sb.voiceover.gain_db,
    musicEnabled: sb.music.enabled,
    musicGainDb: sb.music.gain_db,
    musicFadeInSec: sb.music.fade_in_sec,
    musicFadeOutSec: sb.music.fade_out_sec,
    ducking: { ...sb.music.ducking },
    speechIntervals: speechIntervals.value,
    totalDurationSec: store.totalDurationSec,
  });
}

function togglePlay(): void {
  const willPlay = !store.isPlaying;
  if (willPlay) {
    playbackEngine.unlockFromUserGesture();
  }
  store.setPlaying(willPlay);
}

function jumpBy(deltaSec: number): void {
  store.seekTo(store.currentTimeSec + deltaSec);
}

function setAspect(aspect: PreviewAspect): void {
  store.previewAspect = aspect;
}

function toggleMute(): void {
  audioMuted.value = !audioMuted.value;
  audioEngine.setMuted(audioMuted.value);
  syncVideos(false);
}

function dismissVideoError(): void {
  videoErrorDismissed.value = true;
  playbackEngine.clearError();
}

function handleScrubInput(event: Event): void {
  const input = event.target as HTMLInputElement | null;
  if (!input) {
    return;
  }
  const value = Number.parseFloat(input.value);
  if (Number.isFinite(value)) {
    store.seekTo(value);
  }
}

// Reload decoded Web Audio buffers whenever source URLs change
watch(
  [voiceoverUrl, musicUrl],
  () => {
    void syncAudioTracks();
  },
  { immediate: true },
);

// Update gains, fades, and ducking keyframes live without re-decoding buffers
watch(
  () => [
    store.storyboard?.voiceover.gain_db,
    store.storyboard?.music.enabled,
    store.storyboard?.music.gain_db,
    store.storyboard?.music.fade_in_sec,
    store.storyboard?.music.fade_out_sec,
    store.storyboard?.music.ducking.enabled,
    store.storyboard?.music.ducking.duck_db,
    store.storyboard?.music.ducking.lead_in_sec,
    store.storyboard?.music.ducking.tail_out_sec,
    store.storyboard?.music.ducking.ramp_sec,
    store.storyboard?.music.ducking.min_gap_bridge_sec,
    speechIntervals.value.length,
    store.totalDurationSec,
  ],
  () => {
    syncAudioMixOnly();
  },
);

// Start or pause playback engine when `store.isPlaying` changes
watch(
  () => store.isPlaying,
  (playing) => {
    if (playing) {
      playbackEngine.unlockFromUserGesture();
      void startPlaybackFrom(store.currentTimeSec);
    } else {
      stopClockLoop();
      audioEngine.pause();
      syncVideos(false);
    }
  },
);

// Handle J/K/L shuttle rate changes while playing
watch(
  () => store.shuttleRate,
  () => {
    if (store.isPlaying) {
      void startPlaybackFrom(store.currentTimeSec);
    } else {
      syncVideos(false);
    }
  },
);

// Handle external scrubs (timeline click, transcript jump, range slider, +/-5s)
watch(
  () => store.currentTimeSec,
  (newSec) => {
    if (isInternalClockTick) {
      return;
    }
    if (store.isPlaying) {
      void startPlaybackFrom(newSec);
    } else {
      syncVideos(true);
    }
  },
);

// Force-sync `<video>` when switching active clip segments or clip speed/loop/in_sec
watch(
  () => [
    activeClipSegment.value?.id,
    activeClipSegment.value?.path,
    activeClipSegment.value?.in_sec,
    activeClipSegment.value?.out_sec,
    activeClipSegment.value?.speed,
    activeClipSegment.value?.loop,
    activeClipSegment.value?.mute,
    activeClipSegment.value?.audio_gain_db,
  ],
  () => {
    void nextTick(() => {
      syncVideos(true);
    });
  },
);

onMounted(() => {
  if (videoARef.value && videoBRef.value) {
    playbackEngine.attachVideos(videoARef.value, videoBRef.value);
    syncVideos(true);
  }
  void syncAudioTracks();
});

onUnmounted(() => {
  stopClockLoop();
  playbackEngine.dispose();
  audioEngine.dispose();
});
</script>

<template>
  <section class="flex min-h-0 flex-1 flex-col overflow-hidden">
    <!-- Top Stage Controls Bar -->
    <div
      class="flex shrink-0 items-center justify-between gap-2 border-b border-base-content/10 bg-base-200/45 px-3 py-1.5"
    >
      <!-- Aspect Ratio Toggle -->
      <div class="flex items-center gap-2">
        <div class="join rounded-lg border border-base-content/15 bg-base-100/60 p-0.5">
          <button
            type="button"
            class="btn btn-xs join-item gap-1 border-0"
            :class="
              store.previewAspect === '16:9'
                ? 'bg-primary text-primary-content font-semibold'
                : 'btn-ghost text-base-content/75'
            "
            @click="setAspect('16:9')"
          >
            <Monitor class="h-3.5 w-3.5" :stroke-width="1.75" />
            <span>{{ t('preview.aspect16x9') }}</span>
          </button>
          <button
            type="button"
            class="btn btn-xs join-item gap-1 border-0"
            :class="
              store.previewAspect === '9:16'
                ? 'bg-accent text-accent-content font-semibold'
                : 'btn-ghost text-base-content/75'
            "
            @click="setAspect('9:16')"
          >
            <Smartphone class="h-3.5 w-3.5" :stroke-width="1.75" />
            <span>{{ t('preview.aspect9x16') }}</span>
          </button>
        </div>

        <!-- Active Segment Indicator -->
        <div
          v-if="activeSpan"
          class="hidden items-center gap-1.5 rounded-lg border border-base-content/10 bg-base-100/45 px-2 py-0.5 text-xs md:flex"
        >
          <Film
            v-if="activeSpan.segment.type === 'clip'"
            class="h-3.5 w-3.5 text-primary"
            :stroke-width="1.75"
          />
          <ImageIcon v-else class="h-3.5 w-3.5 text-accent" :stroke-width="1.75" />
          <span class="max-w-44 truncate font-medium text-base-content/90">
            {{ activeSpan.segment.label || activeSpan.segment.id }}
          </span>
        </div>
      </div>

      <!-- Right Stage Badges & Drawer Toggle -->
      <div class="flex items-center gap-1.5">
        <span v-if="isDuckingNow" class="badge badge-xs badge-soft badge-accent gap-1 font-medium">
          <AudioLines class="h-3 w-3" :stroke-width="2" />
          {{ t('preview.duckingActive') }}
        </span>

        <button
          type="button"
          class="btn btn-xs btn-ghost gap-1 text-base-content/80"
          :title="audioMuted ? t('preview.unmutePreview') : t('preview.mutePreview')"
          @click="toggleMute"
        >
          <VolumeX v-if="audioMuted" class="h-3.5 w-3.5 text-warning" :stroke-width="1.75" />
          <Volume2 v-else class="h-3.5 w-3.5 text-primary" :stroke-width="1.75" />
          <span class="hidden sm:inline">
            {{ audioMuted ? t('preview.unmutePreview') : t('preview.mutePreview') }}
          </span>
        </button>

        <button
          type="button"
          class="btn btn-xs gap-1.5"
          :class="
            store.transcriptDrawerOpen
              ? 'btn-primary btn-soft'
              : 'btn-ghost border border-base-content/10 bg-base-100/45'
          "
          @click="store.transcriptDrawerOpen = !store.transcriptDrawerOpen"
        >
          <FileText class="h-3.5 w-3.5" :stroke-width="1.75" />
          <span>{{ t('preview.transcriptToggle') }}</span>
          <span v-if="store.transcript" class="badge badge-xs badge-soft font-mono">
            {{ store.transcript.segments.length }}
          </span>
        </button>
      </div>
    </div>

    <!-- Centered Canvas Stage -->
    <div class="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden p-3">
      <div class="flex h-full w-full items-center justify-center" style="container-type: size">
        <div
          class="relative overflow-hidden rounded-xl border border-base-content/15 bg-black shadow-2xl transition-[width,height] duration-200"
          :style="canvasFrameStyle"
        >
          <!-- Persistent Dual-Video Ping-Pong Slots (never destroyed per cut) -->
          <video
            ref="videoARef"
            class="absolute inset-0 h-full w-full object-cover transition-opacity duration-75"
            :class="
              slotViewState.showVideo && slotViewState.activeSlot === 0
                ? 'z-[2] opacity-100'
                : 'pointer-events-none z-[1] opacity-0'
            "
            playsinline
            preload="auto"
            @loadedmetadata="playbackEngine.handleMediaReady(0)"
            @loadeddata="playbackEngine.handleMediaReady(0)"
            @canplay="playbackEngine.handleMediaReady(0)"
            @seeked="playbackEngine.handleMediaSeeked(0)"
            @error="playbackEngine.handleMediaError(0)"
          />
          <video
            ref="videoBRef"
            class="absolute inset-0 h-full w-full object-cover transition-opacity duration-75"
            :class="
              slotViewState.showVideo && slotViewState.activeSlot === 1
                ? 'z-[2] opacity-100'
                : 'pointer-events-none z-[1] opacity-0'
            "
            playsinline
            preload="auto"
            @loadedmetadata="playbackEngine.handleMediaReady(1)"
            @loadeddata="playbackEngine.handleMediaReady(1)"
            @canplay="playbackEngine.handleMediaReady(1)"
            @seeked="playbackEngine.handleMediaSeeked(1)"
            @error="playbackEngine.handleMediaError(1)"
          />

          <!-- Active Still Image with Real-Time Ken Burns Transform -->
          <img
            v-if="activeImageSegment && activeAssetUrl"
            :src="activeAssetUrl"
            :alt="activeImageSegment.label || activeImageSegment.id"
            class="absolute inset-0 z-[3] h-full w-full object-cover will-change-transform"
            :style="{ transform: imageTransform }"
          />

          <!-- Empty / Fallback Visual Frame -->
          <div
            v-else-if="showFallbackFrame"
            class="absolute inset-0 z-[3] flex h-full w-full flex-col items-center justify-center gap-2 bg-gradient-to-br from-base-200/80 via-base-100/90 to-base-300/70 p-6 text-center"
          >
            <Film class="h-9 w-9 text-base-content/30" :stroke-width="1.5" />
            <p class="text-sm font-medium text-base-content/75">
              {{
                activeSpan
                  ? activeSpan.segment.label || activeSpan.segment.path
                  : t('preview.noSegment')
              }}
            </p>
            <p class="max-w-xs text-xs text-base-content/50">
              {{ t('preview.noVisualAsset') }}
            </p>
          </div>

          <!-- Video / Codec Error Banner -->
          <div
            v-if="videoErrorMessage"
            role="alert"
            class="alert alert-error alert-soft absolute inset-x-3 top-3 z-30 flex items-center gap-2 px-3 py-2 text-xs shadow-lg"
          >
            <AlertTriangle class="h-4 w-4 shrink-0" :stroke-width="2" />
            <span class="min-w-0 flex-1 truncate">
              {{ t('preview.videoError', { detail: videoErrorMessage }) }}
            </span>
            <button
              type="button"
              class="btn btn-ghost btn-xs btn-square h-5 min-h-0 w-5 shrink-0"
              :aria-label="t('app.dismiss')"
              @click="dismissVideoError"
            >
              <X class="h-3.5 w-3.5" :stroke-width="2" />
            </button>
          </div>

          <!-- 9:16 YouTube Shorts Safe-Zone Guide -->
          <div
            v-if="store.previewAspect === '9:16'"
            class="pointer-events-none absolute inset-0 z-10"
            aria-hidden="true"
          >
            <!-- Top header occlusion zone -->
            <div
              class="absolute inset-x-0 top-0 h-[12%] border-b border-dashed border-accent/40 bg-black/20"
            />
            <!-- Right action icons occlusion zone -->
            <div
              class="absolute right-0 top-[38%] bottom-[22%] w-[16%] border-l border-dashed border-accent/40 bg-black/20"
            />
            <!-- Bottom caption / channel bar occlusion zone -->
            <div
              class="absolute inset-x-0 bottom-0 h-[22%] border-t border-dashed border-accent/40 bg-black/25"
            />
            <span
              class="absolute top-2 left-2 rounded-md border border-accent/40 bg-black/60 px-1.5 py-0.5 text-[10px] font-medium tracking-wide text-accent uppercase"
            >
              {{ t('preview.safeZone') }}
            </span>
          </div>

          <!-- Live Subtitle Overlay (Karaoke / Classic) -->
          <div
            v-if="store.activeSubtitleChunk"
            class="pointer-events-none absolute inset-x-4 z-20 flex justify-center text-center"
            :class="store.previewAspect === '9:16' ? 'bottom-[24%]' : 'bottom-[10%]'"
          >
            <p
              class="subtitle-outline max-w-[92%] leading-tight font-extrabold tracking-tight"
              :style="subtitleStyleObj"
            >
              <template
                v-if="
                  store.activeSubtitleChunk.style === 'karaoke' &&
                  store.activeSubtitleChunk.words.length > 0
                "
              >
                <span
                  v-for="(word, wIdx) in store.activeSubtitleChunk.words"
                  :key="`${word.startSecs}-${wIdx}`"
                  class="mx-1 inline-block transition-transform duration-75"
                  :class="word.isActive ? 'scale-105' : ''"
                  :style="word.isActive ? { color: highlightColor } : undefined"
                >
                  {{ word.text }}
                </span>
              </template>
              <template v-else>
                {{ store.activeSubtitleChunk.text }}
              </template>
            </p>
          </div>
        </div>
      </div>
    </div>

    <!-- Transport Controls Bar -->
    <div
      class="flex shrink-0 items-center gap-3 border-t border-base-content/10 bg-base-200/55 px-3 py-2"
    >
      <div class="flex shrink-0 items-center gap-1">
        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square"
          :title="t('preview.prevCut')"
          :aria-label="t('preview.prevCut')"
          @click="store.stepToAdjacentCut(-1)"
        >
          <SkipBack class="h-3.5 w-3.5" :stroke-width="1.75" />
        </button>

        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square"
          :title="t('preview.jumpBack')"
          :aria-label="t('preview.jumpBack')"
          @click="jumpBy(-5)"
        >
          <RotateCcw class="h-3.5 w-3.5" :stroke-width="1.75" />
        </button>

        <button
          type="button"
          class="btn btn-sm btn-circle btn-studio-primary"
          :title="store.isPlaying ? t('preview.pause') : t('preview.play')"
          :aria-label="store.isPlaying ? t('preview.pause') : t('preview.play')"
          @click="togglePlay"
        >
          <Pause v-if="store.isPlaying" class="h-4 w-4 fill-current" :stroke-width="2" />
          <Play v-else class="ml-0.5 h-4 w-4 fill-current" :stroke-width="2" />
        </button>

        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square"
          :title="t('preview.jumpForward')"
          :aria-label="t('preview.jumpForward')"
          @click="jumpBy(5)"
        >
          <RotateCw class="h-3.5 w-3.5" :stroke-width="1.75" />
        </button>

        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square"
          :title="t('preview.nextCut')"
          :aria-label="t('preview.nextCut')"
          @click="store.stepToAdjacentCut(1)"
        >
          <SkipForward class="h-3.5 w-3.5" :stroke-width="1.75" />
        </button>
      </div>

      <div class="flex shrink-0 items-center gap-1.5">
        <span class="font-mono text-xs text-base-content/85">
          {{ formatTimecode(store.currentTimeSec) }}
          <span class="text-base-content/45">/</span>
          {{ formatTimecode(store.totalDurationSec) }}
        </span>
        <span v-if="shuttleBadgeLabel" class="badge badge-xs badge-soft badge-accent font-mono">
          {{ shuttleBadgeLabel }}
        </span>
      </div>

      <input
        type="range"
        min="0"
        :max="scrubberMax"
        step="0.05"
        :value="store.currentTimeSec"
        class="range range-primary range-xs flex-1"
        aria-label="Timeline scrubber"
        @input="handleScrubInput"
      />
    </div>
  </section>
</template>
