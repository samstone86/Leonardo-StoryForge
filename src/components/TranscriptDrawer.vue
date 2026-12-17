<script setup lang="ts">
import { computed } from 'vue';
import { Clock, FileText, PauseCircle, Plus, Sparkles, X } from 'lucide-vue-next';
import { useI18n } from '@/i18n';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import { formatTimecode, type ChapterPause } from '@/types/storyboard';

const { t } = useI18n();
const store = useStoryforgeStore();

const pauses = computed<readonly ChapterPause[]>(() => store.transcript?.chapter_pauses ?? []);
const segments = computed(() => store.transcript?.segments ?? []);

function isSegmentActive(startSecs: number, endSecs: number): boolean {
  return store.currentTimeSec >= startSecs && store.currentTimeSec <= endSecs;
}

function handleSeekPause(pause: ChapterPause): void {
  store.seekTo(pause.suggested_anchor_sec);
}

function handleSetShortStart(pause: ChapterPause): void {
  const anchor = pause.suggested_anchor_sec;
  store.seekTo(anchor);
  store.addShort(anchor);
  store.inspectorTab = 'shorts';
}

function handleSetShortEnd(pause: ChapterPause): void {
  const anchor = pause.suggested_anchor_sec;
  store.seekTo(anchor);
  const shorts = store.storyboard?.shorts ?? [];
  const selectedIdx = store.selectedShortName
    ? shorts.findIndex((s) => s.name === store.selectedShortName)
    : shorts.length - 1;
  const targetShort = selectedIdx >= 0 ? shorts[selectedIdx] : undefined;

  if (targetShort && anchor > targetShort.start_sec + 0.5) {
    store.updateShort(selectedIdx, { end_sec: Math.round(anchor * 100) / 100 });
  } else {
    const start = Math.max(0, anchor - 15);
    store.addShort(start, anchor);
  }
  store.inspectorTab = 'shorts';
}
</script>

<template>
  <section
    class="glass-panel-strong flex h-48 shrink-0 flex-col border-t border-base-content/10"
    :aria-label="t('transcript.title')"
  >
    <!-- Header -->
    <div
      class="flex shrink-0 items-center justify-between gap-2 border-b border-base-content/10 px-3 py-1.5"
    >
      <div class="flex items-center gap-2">
        <FileText class="h-3.5 w-3.5 text-primary" :stroke-width="1.75" />
        <span class="text-xs font-semibold text-base-content">{{ t('transcript.title') }}</span>
        <span v-if="segments.length > 0" class="badge badge-xs badge-soft badge-primary font-mono">
          {{ t('transcript.segmentsCount', { count: segments.length }) }}
        </span>
        <span class="hidden text-[11px] text-base-content/55 lg:inline">
          {{ t('transcript.clickToSeek') }}
        </span>
      </div>
      <button
        type="button"
        class="btn btn-ghost btn-xs btn-square"
        :aria-label="t('app.close')"
        @click="store.transcriptDrawerOpen = false"
      >
        <X class="h-3.5 w-3.5" :stroke-width="1.75" />
      </button>
    </div>

    <!-- Empty state -->
    <div
      v-if="!store.transcript"
      class="flex flex-1 flex-col items-center justify-center gap-2 px-4 text-center"
    >
      <p class="max-w-md text-xs text-base-content/65">{{ t('transcript.empty') }}</p>
      <button
        type="button"
        class="btn btn-xs btn-outline border-primary/40 text-primary gap-1.5"
        :disabled="store.isBusy"
        @click="store.whisperModalOpen = true"
      >
        <Sparkles class="h-3.5 w-3.5" :stroke-width="1.75" />
        <span>{{ t('toolbar.analyzeWhisper') }}</span>
      </button>
    </div>

    <!-- Transcript content -->
    <div v-else class="flex min-h-0 flex-1 flex-col">
      <!-- Chapter pauses bar -->
      <div
        class="flex shrink-0 items-center gap-2 border-b border-base-content/10 bg-base-100/40 px-3 py-1.5"
      >
        <span class="flex shrink-0 items-center gap-1 text-[11px] font-semibold text-accent">
          <PauseCircle class="h-3.5 w-3.5" :stroke-width="1.75" />
          {{ t('transcript.chapterPauses') }}
        </span>

        <div v-if="pauses.length === 0" class="text-[11px] text-base-content/50">
          {{ t('transcript.noPauses') }}
        </div>

        <div v-else class="studio-scroll flex flex-1 items-center gap-1.5 overflow-x-auto pb-0.5">
          <div
            v-for="(pause, idx) in pauses"
            :key="`${pause.start_sec}-${idx}`"
            class="flex shrink-0 items-center gap-1 rounded-full border border-accent/30 bg-accent/10 px-2 py-0.5 text-[11px]"
          >
            <button
              type="button"
              class="font-mono font-medium text-accent hover:underline"
              @click="handleSeekPause(pause)"
            >
              {{
                t('transcript.pauseBadge', {
                  duration: pause.duration_sec.toFixed(1),
                  time: formatTimecode(pause.suggested_anchor_sec),
                })
              }}
            </button>
            <span class="h-3 w-px bg-accent/25" aria-hidden="true" />
            <button
              type="button"
              class="inline-flex items-center gap-0.5 text-[10px] text-base-content/80 hover:text-primary"
              :title="t('transcript.setShortStart')"
              @click="handleSetShortStart(pause)"
            >
              <Plus class="h-2.5 w-2.5" :stroke-width="2" />
              <span>{{ t('transcript.setShortStart').replace(/^\+\s*/, '') }}</span>
            </button>
            <button
              type="button"
              class="inline-flex items-center gap-0.5 text-[10px] text-base-content/80 hover:text-accent"
              :title="t('transcript.setShortEnd')"
              @click="handleSetShortEnd(pause)"
            >
              <span>{{ t('transcript.setShortEnd').replace(/^\+\s*/, '') }}</span>
            </button>
          </div>
        </div>
      </div>

      <!-- Scrollable transcript segments -->
      <div class="studio-scroll flex-1 space-y-1 overflow-y-auto px-3 py-1.5">
        <button
          v-for="seg in segments"
          :key="seg.id"
          type="button"
          class="flex w-full items-start gap-2.5 rounded-lg border px-2.5 py-1.5 text-left text-xs transition-colors"
          :class="
            isSegmentActive(seg.startSecs, seg.endSecs)
              ? 'border-primary/45 bg-primary/15 text-base-content'
              : 'border-transparent bg-base-100/35 text-base-content/80 hover:border-base-content/15 hover:bg-base-300/35'
          "
          @click="store.seekTo(seg.startSecs)"
        >
          <span
            class="mt-0.5 inline-flex shrink-0 items-center gap-1 font-mono text-[11px]"
            :class="
              isSegmentActive(seg.startSecs, seg.endSecs) ? 'text-primary' : 'text-base-content/55'
            "
          >
            <Clock class="h-3 w-3" :stroke-width="1.75" />
            {{ formatTimecode(seg.startSecs) }}
          </span>
          <span class="min-w-0 flex-1 leading-relaxed">{{ seg.text }}</span>
        </button>
      </div>
    </div>
  </section>
</template>
