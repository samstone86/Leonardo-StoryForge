<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { Copy, Maximize2, Plus, Scissors, Trash2, Upload, ZoomIn, ZoomOut } from 'lucide-vue-next';
import StoryforgeTimelineCanvas from '@/components/StoryforgeTimelineCanvas.vue';
import { useI18n } from '@/i18n';
import { isTauriRuntime } from '@/services/api';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import { formatTimecode } from '@/types/storyboard';

const { t } = useI18n();
const store = useStoryforgeStore();

const canvasCompRef = ref<InstanceType<typeof StoryforgeTimelineCanvas> | null>(null);
const isExternalDragOver = ref<boolean>(false);

let unlistenTauriDrop: UnlistenFn | null = null;
let unlistenTauriEnter: UnlistenFn | null = null;
let unlistenTauriLeave: UnlistenFn | null = null;

const zoomPercentLabel = computed<number>(() => canvasCompRef.value?.zoomPercent ?? 100);
const isEmptyEpisode = computed<boolean>(
  () =>
    store.segmentSpans.length === 0 && (store.storyboard?.voiceover.path.trim().length ?? 0) === 0,
);

function handleExternalDragOver(event: DragEvent): void {
  event.preventDefault();
  isExternalDragOver.value = true;
}

function handleExternalDragLeave(event: DragEvent): void {
  const currentTarget = event.currentTarget as HTMLElement | null;
  const related = event.relatedTarget as Node | null;
  if (currentTarget && related && currentTarget.contains(related)) {
    return;
  }
  isExternalDragOver.value = false;
}

function handleExternalDrop(event: DragEvent): void {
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

function handleDuplicateSelected(): void {
  const id = store.selectedSegmentId;
  if (!id) {
    return;
  }
  store.duplicateSegment(id);
  store.scheduleAutoSave();
}

function handleDeleteSelected(): void {
  const id = store.selectedSegmentId;
  if (!id) {
    return;
  }
  store.removeSegment(id);
  store.scheduleAutoSave();
}

function handleAddShort(): void {
  const spec = store.addShort();
  if (spec) {
    store.inspectorTab = 'shorts';
    store.scheduleAutoSave();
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

    <!-- Timeline Header Toolbar -->
    <div
      class="flex shrink-0 items-center justify-between gap-2 border-b border-base-content/10 px-3 py-1"
    >
      <div class="flex min-w-0 items-center gap-2">
        <span class="text-xs font-semibold text-base-content">{{ t('timeline.title') }}</span>
        <span class="badge badge-xs badge-soft badge-primary font-mono">
          {{ t('timeline.total', { time: formatTimecode(store.totalDurationSec) }) }}
        </span>
        <span class="hidden truncate text-[11px] text-base-content/45 xl:inline">
          {{ t('timeline.shortcutsHint') }}
        </span>
      </div>

      <div class="flex shrink-0 items-center gap-1.5">
        <!-- Zoom Controls -->
        <div class="join rounded-lg border border-base-content/12 bg-base-100/50">
          <button
            type="button"
            class="btn btn-ghost btn-xs join-item h-6 min-h-0 px-1.5"
            :title="t('timeline.zoomOut')"
            :aria-label="t('timeline.zoomOut')"
            @click="canvasCompRef?.zoomOut()"
          >
            <ZoomOut class="h-3.5 w-3.5" :stroke-width="1.75" />
          </button>
          <span
            class="join-item flex items-center px-1.5 font-mono text-[10px] text-base-content/75"
          >
            {{ zoomPercentLabel }}%
          </span>
          <button
            type="button"
            class="btn btn-ghost btn-xs join-item h-6 min-h-0 px-1.5"
            :title="t('timeline.zoomIn')"
            :aria-label="t('timeline.zoomIn')"
            @click="canvasCompRef?.zoomIn()"
          >
            <ZoomIn class="h-3.5 w-3.5" :stroke-width="1.75" />
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-xs join-item h-6 min-h-0 px-1.5"
            :title="t('timeline.zoomFit')"
            :aria-label="t('timeline.zoomFit')"
            @click="canvasCompRef?.zoomToFit()"
          >
            <Maximize2 class="h-3 w-3" :stroke-width="1.75" />
          </button>
        </div>

        <!-- Segment Quick Actions -->
        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square h-6 min-h-0 w-6"
          :disabled="!store.selectedSegmentId"
          :title="t('timeline.duplicate')"
          :aria-label="t('timeline.duplicate')"
          @click="handleDuplicateSelected"
        >
          <Copy class="h-3.5 w-3.5" :stroke-width="1.75" />
        </button>

        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square h-6 min-h-0 w-6 text-error"
          :disabled="!store.selectedSegmentId"
          :title="t('timeline.delete')"
          :aria-label="t('timeline.delete')"
          @click="handleDeleteSelected"
        >
          <Trash2 class="h-3.5 w-3.5" :stroke-width="1.75" />
        </button>

        <button
          type="button"
          class="btn btn-xs btn-accent btn-soft h-6 min-h-0 gap-1 px-2 font-semibold"
          :disabled="!store.hasEpisode"
          @click="handleAddShort"
        >
          <Scissors class="h-3 w-3" :stroke-width="2" />
          <span>{{ t('timeline.addShort') }}</span>
        </button>

        <button
          type="button"
          class="btn btn-xs btn-primary btn-soft h-6 min-h-0 gap-1 px-2 font-semibold"
          :disabled="store.isBusy"
          @click="store.importAssets()"
        >
          <Plus class="h-3.5 w-3.5" :stroke-width="2" />
          <span>{{ t('timeline.importAssets').replace(/^\+\s*/, '') }}</span>
        </button>
      </div>
    </div>

    <!-- PreCut-Style 4-Track Canvas Timeline -->
    <div class="relative min-h-0 flex-1 overflow-hidden">
      <StoryforgeTimelineCanvas ref="canvasCompRef" />

      <!-- Inviting Empty-State CTA over empty visuals area -->
      <button
        v-if="isEmptyEpisode"
        type="button"
        class="btn btn-sm btn-ghost absolute top-[62px] left-1/2 z-20 -translate-x-1/2 gap-2 rounded-xl border border-dashed border-base-content/25 bg-base-100/80 px-4 text-xs text-base-content/75 backdrop-blur-sm hover:border-primary/60 hover:text-base-content"
        @click="store.importAssets()"
      >
        <Upload class="h-4 w-4 text-primary" :stroke-width="1.75" />
        <span>{{ t('timeline.emptySegments') }}</span>
      </button>
    </div>
  </section>
</template>
