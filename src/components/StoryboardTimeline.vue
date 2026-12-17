<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { Copy, Film, Image as ImageIcon, Plus, Scissors, Trash2, Upload } from 'lucide-vue-next';
import { useI18n } from '@/i18n';
import { isTauriRuntime } from '@/services/api';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import { formatTimecode, type SegmentSpan, type ShortSpec } from '@/types/storyboard';

const PIXELS_PER_SECOND = 28;
const MIN_TRACK_WIDTH_PX = 840;

const { t } = useI18n();
const store = useStoryforgeStore();

const rulerRef = ref<HTMLDivElement | null>(null);
const isScrubbingRuler = ref<boolean>(false);
const draggedIndex = ref<number | null>(null);
const dropTargetIndex = ref<number | null>(null);
const isExternalDragOver = ref<boolean>(false);

let unlistenTauriDrop: UnlistenFn | null = null;
let unlistenTauriEnter: UnlistenFn | null = null;
let unlistenTauriLeave: UnlistenFn | null = null;

const timelineDurationSec = computed<number>(() => Math.max(store.totalDurationSec, 30));

const trackWidthPx = computed<number>(() =>
  Math.max(MIN_TRACK_WIDTH_PX, Math.ceil((timelineDurationSec.value + 4) * PIXELS_PER_SECOND)),
);

const playheadLeftPx = computed<number>(() => store.currentTimeSec * PIXELS_PER_SECOND);

const rulerTicks = computed<Array<{ sec: number; major: boolean; leftPx: number }>>(() => {
  const maxSec = Math.ceil(timelineDurationSec.value + 2);
  const ticks: Array<{ sec: number; major: boolean; leftPx: number }> = [];
  for (let sec = 0; sec <= maxSec; sec += 1) {
    ticks.push({
      sec,
      major: sec % 5 === 0,
      leftPx: sec * PIXELS_PER_SECOND,
    });
  }
  return ticks;
});

const shortsList = computed<readonly ShortSpec[]>(() => store.storyboard?.shorts ?? []);

function seekFromClientX(clientX: number): void {
  const ruler = rulerRef.value;
  if (!ruler) {
    return;
  }
  const rect = ruler.getBoundingClientRect();
  const offsetX = Math.max(0, clientX - rect.left);
  store.seekTo(offsetX / PIXELS_PER_SECOND);
}

function handleRulerPointerDown(event: PointerEvent): void {
  isScrubbingRuler.value = true;
  (event.currentTarget as HTMLElement | null)?.setPointerCapture?.(event.pointerId);
  seekFromClientX(event.clientX);
}

function handleRulerPointerMove(event: PointerEvent): void {
  if (!isScrubbingRuler.value) {
    return;
  }
  seekFromClientX(event.clientX);
}

function handleRulerPointerUp(): void {
  isScrubbingRuler.value = false;
}

function segmentWidthPx(span: SegmentSpan): number {
  return Math.max(64, Math.round(span.durationSec * PIXELS_PER_SECOND));
}

function shortStyle(short: ShortSpec): Record<string, string> {
  const left = Math.max(0, short.start_sec * PIXELS_PER_SECOND);
  const width = Math.max(28, (short.end_sec - short.start_sec) * PIXELS_PER_SECOND);
  return {
    left: `${left}px`,
    width: `${width}px`,
  };
}

function handleSelectSegment(span: SegmentSpan): void {
  store.selectedSegmentId = span.segment.id;
  store.inspectorTab = 'segment';
  store.seekTo(span.startSec);
}

function handleSelectShort(short: ShortSpec): void {
  store.selectedShortName = short.name;
  store.inspectorTab = 'shorts';
  store.seekTo(short.start_sec);
}

function handleDragStart(index: number, event: DragEvent): void {
  draggedIndex.value = index;
  if (event.dataTransfer) {
    event.dataTransfer.effectAllowed = 'move';
    event.dataTransfer.setData('text/plain', String(index));
  }
}

function handleDragOverCard(index: number, event: DragEvent): void {
  if (draggedIndex.value === null) {
    return;
  }
  event.preventDefault();
  if (event.dataTransfer) {
    event.dataTransfer.dropEffect = 'move';
  }
  dropTargetIndex.value = index;
}

function handleDropCard(targetIndex: number, event: DragEvent): void {
  if (draggedIndex.value === null) {
    return;
  }
  event.preventDefault();
  const fromIdx = draggedIndex.value;
  draggedIndex.value = null;
  dropTargetIndex.value = null;

  if (fromIdx !== targetIndex) {
    store.reorderSegments(fromIdx, targetIndex);
    if (isTauriRuntime()) {
      void store.saveCurrentStoryboard();
    }
  }
}

function handleDragEnd(): void {
  draggedIndex.value = null;
  dropTargetIndex.value = null;
}

function handleExternalDragOver(event: DragEvent): void {
  if (draggedIndex.value !== null) {
    return;
  }
  event.preventDefault();
  isExternalDragOver.value = true;
}

function handleExternalDragLeave(event: DragEvent): void {
  if (draggedIndex.value !== null) {
    return;
  }
  const currentTarget = event.currentTarget as HTMLElement | null;
  const related = event.relatedTarget as Node | null;
  if (currentTarget && related && currentTarget.contains(related)) {
    return;
  }
  isExternalDragOver.value = false;
}

function handleExternalDrop(event: DragEvent): void {
  if (draggedIndex.value !== null) {
    return;
  }
  event.preventDefault();
  isExternalDragOver.value = false;

  const files = event.dataTransfer?.files;
  if (!files || files.length === 0) {
    return;
  }
  const paths: string[] = [];
  for (let i = 0; i < files.length; i += 1) {
    const file = files[i] as (File & { path?: string }) | undefined;
    if (file?.path) {
      paths.push(file.path);
    }
  }
  if (paths.length > 0) {
    void store.importAssets(paths);
  }
}

function handleDuplicate(id: string): void {
  store.duplicateSegment(id);
  if (isTauriRuntime()) {
    void store.saveCurrentStoryboard();
  }
}

function handleDelete(id: string): void {
  store.removeSegment(id);
  if (isTauriRuntime()) {
    void store.saveCurrentStoryboard();
  }
}

onMounted(async () => {
  if (!isTauriRuntime()) {
    return;
  }
  try {
    unlistenTauriEnter = await listen('tauri://drag-enter', () => {
      isExternalDragOver.value = true;
    });
    unlistenTauriLeave = await listen('tauri://drag-leave', () => {
      isExternalDragOver.value = false;
    });
    unlistenTauriDrop = await listen<{ paths?: string[] }>('tauri://drag-drop', (event) => {
      isExternalDragOver.value = false;
      const paths = event.payload?.paths ?? [];
      if (paths.length > 0 && store.hasEpisode && !store.isBusy) {
        void store.importAssets(paths);
      }
    });
  } catch (err) {
    console.warn('[timeline] Failed to bind Tauri drag-drop listeners:', err);
  }
});

onUnmounted(() => {
  unlistenTauriDrop?.();
  unlistenTauriEnter?.();
  unlistenTauriLeave?.();
});
</script>

<template>
  <section
    class="glass-panel-strong relative flex h-full flex-col border-t border-base-content/10 select-none"
    @dragover="handleExternalDragOver"
    @dragleave="handleExternalDragLeave"
    @drop="handleExternalDrop"
  >
    <!-- External File Drop Overlay -->
    <div
      v-if="isExternalDragOver"
      class="pointer-events-none absolute inset-1.5 z-40 flex flex-col items-center justify-center gap-1.5 rounded-xl border-2 border-dashed border-primary bg-base-100/90 backdrop-blur-sm"
    >
      <Upload class="h-6 w-6 text-primary" :stroke-width="2" />
      <span class="text-sm font-semibold text-primary">{{ t('timeline.dropHint') }}</span>
    </div>

    <!-- Timeline Header Bar -->
    <div
      class="flex shrink-0 items-center justify-between gap-2 border-b border-base-content/10 px-3 py-1.5"
    >
      <div class="flex items-center gap-2">
        <span class="text-xs font-semibold text-base-content">{{ t('timeline.title') }}</span>
        <span class="badge badge-xs badge-soft badge-primary font-mono">
          {{ t('timeline.total', { time: formatTimecode(store.totalDurationSec) }) }}
        </span>
        <span class="hidden text-[11px] text-base-content/50 md:inline">
          {{ t('timeline.dropHint') }}
        </span>
      </div>

      <button
        type="button"
        class="btn btn-xs btn-primary btn-soft gap-1 font-semibold"
        :disabled="store.isBusy"
        @click="store.importAssets()"
      >
        <Plus class="h-3.5 w-3.5" :stroke-width="2" />
        <span>{{ t('timeline.importAssets').replace(/^\+\s*/, '') }}</span>
      </button>
    </div>

    <!-- Horizontally Scrollable Timeline Canvas -->
    <div class="studio-scroll relative min-h-0 flex-1 overflow-x-auto overflow-y-hidden px-3 pb-2">
      <div class="relative h-full" :style="{ width: `${trackWidthPx}px` }">
        <!-- Interactive Time Ruler -->
        <div
          ref="rulerRef"
          class="relative h-6 cursor-ew-resize border-b border-base-content/10"
          @pointerdown="handleRulerPointerDown"
          @pointermove="handleRulerPointerMove"
          @pointerup="handleRulerPointerUp"
          @pointercancel="handleRulerPointerUp"
        >
          <div
            v-for="tick in rulerTicks"
            :key="tick.sec"
            class="absolute bottom-0 flex flex-col items-start"
            :style="{ left: `${tick.leftPx}px` }"
          >
            <span
              v-if="tick.major"
              class="mb-0.5 -translate-x-1/2 font-mono text-[10px] text-base-content/55"
            >
              {{ formatTimecode(tick.sec).slice(0, 5) }}
            </span>
            <span
              class="w-px"
              :class="tick.major ? 'h-2.5 bg-base-content/35' : 'h-1.5 bg-base-content/15'"
            />
          </div>
        </div>

        <!-- 9:16 Short Range Brackets Track -->
        <div class="relative mt-1 h-5 w-full">
          <button
            v-for="(short, idx) in shortsList"
            :key="`${short.name}-${idx}`"
            type="button"
            class="absolute top-0 flex h-5 items-center gap-1 overflow-hidden rounded-md border px-1.5 text-[10px] font-semibold transition-colors"
            :class="
              store.selectedShortName === short.name
                ? 'border-accent bg-accent/30 text-accent glow-accent'
                : 'border-accent/55 bg-accent/15 text-accent/90 hover:bg-accent/25'
            "
            :style="shortStyle(short)"
            :title="`${short.name} (${formatTimecode(short.start_sec)} – ${formatTimecode(short.end_sec)})`"
            @click="handleSelectShort(short)"
          >
            <Scissors class="h-2.5 w-2.5 shrink-0" :stroke-width="2" />
            <span class="truncate">{{ short.name }}</span>
          </button>
        </div>

        <!-- Storyboard Segments Strip -->
        <div class="relative mt-1.5 flex h-24 items-stretch">
          <div
            v-if="store.segmentSpans.length === 0"
            class="flex h-full w-full max-w-2xl cursor-pointer items-center justify-center gap-2 rounded-xl border border-dashed border-base-content/20 bg-base-100/35 px-4 text-xs text-base-content/60 transition-colors hover:border-primary/50 hover:text-base-content"
            @click="store.importAssets()"
          >
            <Upload class="h-4 w-4 text-primary" :stroke-width="1.75" />
            <span>{{ t('timeline.emptySegments') }}</span>
          </div>

          <div
            v-for="span in store.segmentSpans"
            :key="span.segment.id"
            draggable="true"
            class="group relative mr-1 flex h-full shrink-0 cursor-grab flex-col justify-between overflow-hidden rounded-xl border p-2 transition-all active:cursor-grabbing"
            :class="[
              store.selectedSegmentId === span.segment.id
                ? 'border-primary bg-primary/15 glow-primary'
                : store.activeSegmentSpan?.segment.id === span.segment.id
                  ? 'border-secondary/50 bg-base-200/85'
                  : 'border-base-content/12 bg-base-100/65 hover:border-base-content/30',
              draggedIndex === span.index ? 'opacity-45' : '',
              dropTargetIndex === span.index && draggedIndex !== span.index
                ? 'ring-2 ring-primary ring-offset-1 ring-offset-base-100'
                : '',
            ]"
            :style="{ width: `${segmentWidthPx(span)}px` }"
            @click="handleSelectSegment(span)"
            @dragstart="handleDragStart(span.index, $event)"
            @dragover="handleDragOverCard(span.index, $event)"
            @drop="handleDropCard(span.index, $event)"
            @dragend="handleDragEnd"
          >
            <!-- Top Row: Type Badge + Duration + Quick Actions -->
            <div class="flex items-center justify-between gap-1">
              <span
                class="badge badge-xs gap-0.5 font-bold"
                :class="
                  span.segment.type === 'clip'
                    ? 'badge-soft badge-primary'
                    : 'badge-soft badge-accent'
                "
              >
                <Film v-if="span.segment.type === 'clip'" class="h-2.5 w-2.5" :stroke-width="2" />
                <ImageIcon v-else class="h-2.5 w-2.5" :stroke-width="2" />
                {{
                  span.segment.type === 'clip' ? t('timeline.clipBadge') : t('timeline.imageBadge')
                }}
              </span>

              <div class="flex items-center gap-0.5">
                <span class="font-mono text-[10px] text-base-content/65 group-hover:hidden">
                  {{ span.durationSec.toFixed(1) }}s
                </span>
                <div class="hidden items-center gap-0.5 group-hover:flex">
                  <button
                    type="button"
                    class="btn btn-ghost btn-xs h-5 min-h-0 w-5 p-0"
                    :title="t('timeline.duplicate')"
                    @click.stop="handleDuplicate(span.segment.id)"
                  >
                    <Copy class="h-3 w-3" :stroke-width="1.75" />
                  </button>
                  <button
                    type="button"
                    class="btn btn-ghost btn-xs h-5 min-h-0 w-5 p-0 text-error"
                    :title="t('timeline.delete')"
                    @click.stop="handleDelete(span.segment.id)"
                  >
                    <Trash2 class="h-3 w-3" :stroke-width="1.75" />
                  </button>
                </div>
              </div>
            </div>

            <!-- Middle: Label -->
            <p
              class="truncate text-xs font-semibold text-base-content"
              :title="span.segment.label || span.segment.path"
            >
              {{ span.segment.label || span.segment.id }}
            </p>

            <!-- Bottom: Micro-badges -->
            <div class="flex flex-wrap items-center gap-1">
              <template v-if="span.segment.type === 'clip'">
                <span
                  v-if="Math.abs(span.segment.speed - 1) > 0.01"
                  class="rounded bg-primary/20 px-1 py-0.5 font-mono text-[9px] font-bold text-primary"
                >
                  {{ span.segment.speed.toFixed(2).replace(/\.?0+$/, '') }}x
                </span>
                <span
                  v-if="span.segment.loop"
                  class="rounded bg-secondary/20 px-1 py-0.5 text-[9px] font-bold text-secondary"
                >
                  {{ t('timeline.loopBadge') }}
                </span>
              </template>
              <template v-else>
                <span
                  v-if="span.segment.zoom === 'in'"
                  class="rounded bg-accent/20 px-1 py-0.5 text-[9px] font-bold text-accent"
                >
                  {{ t('timeline.zoomInBadge') }}
                </span>
                <span
                  v-else-if="span.segment.zoom === 'out'"
                  class="rounded bg-accent/20 px-1 py-0.5 text-[9px] font-bold text-accent"
                >
                  {{ t('timeline.zoomOutBadge') }}
                </span>
              </template>
            </div>
          </div>
        </div>

        <!-- Playhead Needle -->
        <div
          class="pointer-events-none absolute top-0 bottom-0 z-30 w-0.5 bg-primary shadow-[0_0_10px_var(--color-primary)]"
          :style="{ left: `${playheadLeftPx}px` }"
          aria-hidden="true"
        >
          <span
            class="absolute -top-0.5 -left-1.5 h-0 w-0 border-x-[6px] border-t-[7px] border-x-transparent border-t-primary"
          />
        </div>
      </div>
    </div>
  </section>
</template>
