<script setup lang="ts">
import { computed, ref } from 'vue';
import {
  Check,
  Clapperboard,
  Cpu,
  Film,
  FolderOpen,
  FolderPlus,
  Globe,
  Mic,
  Play,
  Smartphone,
  Sparkles,
  Square,
  ExternalLink,
} from 'lucide-vue-next';
import { useI18n } from '@/i18n';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import type { WhisperModelSize } from '@/types/storyboard';

const emit = defineEmits<{
  (e: 'open-new-episode'): void;
}>();

const { t, locale, availableLocales, setLocale } = useI18n();
const store = useStoryforgeStore();
const langDropdownRef = ref<HTMLDetailsElement | null>(null);

const voiceoverBasename = computed<string>(() => {
  const raw = store.storyboard?.voiceover.path.trim() ?? '';
  if (raw.length === 0) {
    return '';
  }
  const parts = raw.split(/[\\/]/);
  return parts[parts.length - 1] ?? raw;
});

const hasVoiceover = computed<boolean>(() => voiceoverBasename.value.length > 0);

const whisperReady = computed<boolean>(
  () =>
    Boolean(store.whisperStatus?.binary_available) &&
    (store.whisperStatus?.installed_models.length ?? 0) > 0,
);

const shortsCount = computed<number>(() => store.storyboard?.shorts.length ?? 0);

const progressPercent = computed<number>(() => {
  const pct = store.progress?.percent;
  if (pct === undefined || !Number.isFinite(pct)) {
    return 0;
  }
  return Math.min(100, Math.max(0, Math.round(pct)));
});

function pickPreferredWhisperModel(): WhisperModelSize {
  const installed = store.whisperStatus?.installed_models ?? [];
  if (installed.includes('base')) {
    return 'base';
  }
  return installed[0] ?? 'base';
}

async function handleQuickAnalyze(): Promise<void> {
  await store.runAnalyze(pickPreferredWhisperModel(), 'auto', 1.2);
}

function handleSelectLocale(code: string): void {
  setLocale(code);
  if (langDropdownRef.value) {
    langDropdownRef.value.open = false;
  }
}
</script>

<template>
  <header
    class="glass-panel-strong relative z-30 flex shrink-0 flex-col border-b border-base-content/10"
  >
    <div class="flex flex-wrap items-center justify-between gap-2 px-3 py-2">
      <!-- Left: Brand + Active Episode + Open/New -->
      <div class="flex min-w-0 items-center gap-2">
        <div class="flex items-center gap-2">
          <span
            class="glow-primary flex h-8 w-8 shrink-0 items-center justify-center rounded-xl bg-gradient-to-br from-primary to-secondary text-primary-content"
          >
            <Clapperboard class="h-4.5 w-4.5" :stroke-width="2" />
          </span>
          <span class="hidden text-sm font-bold tracking-tight text-base-content sm:inline">
            {{ t('app.name') }}
          </span>
        </div>

        <template v-if="store.hasEpisode && store.storyboard">
          <span class="h-4 w-px bg-base-content/15" aria-hidden="true" />

          <div
            class="flex max-w-52 items-center gap-1.5 rounded-lg border border-base-content/10 bg-base-100/55 px-2.5 py-1"
            :title="store.episodeDir ?? store.storyboard.title"
          >
            <span
              class="h-2 w-2 shrink-0 rounded-full"
              :class="store.isDirty ? 'bg-warning' : 'bg-success'"
              :title="store.isDirty ? t('toolbar.unsaved') : t('toolbar.saved')"
            />
            <span class="truncate text-xs font-semibold text-base-content">
              {{ store.storyboard.title }}
            </span>
          </div>

          <button
            v-if="store.episodeDir"
            type="button"
            class="btn btn-ghost btn-xs btn-square text-base-content/75 hover:text-base-content"
            :title="t('toolbar.openFolder')"
            :aria-label="t('toolbar.openFolder')"
            @click="store.openPath(store.episodeDir)"
          >
            <FolderOpen class="h-3.5 w-3.5" :stroke-width="1.75" />
          </button>
        </template>

        <div class="flex items-center gap-1">
          <button
            type="button"
            class="btn btn-ghost btn-xs gap-1 text-base-content/80 hover:text-base-content"
            :disabled="store.isBusy"
            @click="emit('open-new-episode')"
          >
            <FolderPlus class="h-3.5 w-3.5" :stroke-width="1.75" />
            <span class="hidden md:inline">{{ t('toolbar.newEpisode') }}</span>
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-xs gap-1 text-base-content/80 hover:text-base-content"
            :disabled="store.isBusy"
            @click="store.openEpisode()"
          >
            <FolderOpen class="h-3.5 w-3.5" :stroke-width="1.75" />
            <span class="hidden md:inline">{{ t('toolbar.openEpisode') }}</span>
          </button>
        </div>
      </div>

      <!-- Center: Voiceover + Analyze + Whisper status -->
      <div v-if="store.hasEpisode" class="flex items-center gap-1.5">
        <span
          class="badge badge-sm gap-1.5 border"
          :class="
            hasVoiceover
              ? 'badge-soft badge-info border-info/25'
              : 'badge-soft badge-warning border-warning/25'
          "
          :title="store.storyboard?.voiceover.path || t('toolbar.noVoiceover')"
        >
          <Mic class="h-3 w-3 shrink-0" :stroke-width="2" />
          <span class="max-w-32 truncate">
            {{ hasVoiceover ? voiceoverBasename : t('toolbar.noVoiceover') }}
          </span>
        </span>

        <button
          type="button"
          class="btn btn-xs btn-outline border-primary/40 text-primary hover:border-primary hover:bg-primary/15 gap-1.5"
          :disabled="!hasVoiceover || store.isBusy"
          @click="handleQuickAnalyze"
        >
          <Sparkles class="h-3.5 w-3.5" :stroke-width="1.75" />
          <span>{{ t('toolbar.analyzeWhisper') }}</span>
        </button>

        <button
          type="button"
          class="btn btn-xs btn-ghost gap-1.5 border border-base-content/10 bg-base-100/45"
          @click="store.whisperModalOpen = true"
        >
          <span
            class="h-2 w-2 rounded-full"
            :class="whisperReady ? 'bg-success' : 'bg-warning'"
            aria-hidden="true"
          />
          <span class="text-xs">
            {{ whisperReady ? t('toolbar.whisperReady') : t('toolbar.whisperMissing') }}
          </span>
        </button>
      </div>

      <!-- Right: NVENC + Render Actions + Cancel + Language -->
      <div class="flex items-center gap-2">
        <template v-if="store.hasEpisode">
          <label
            class="flex cursor-pointer items-center gap-1.5 rounded-lg border border-base-content/10 bg-base-100/45 px-2 py-1 text-xs"
            :title="t('toolbar.nvenc')"
          >
            <Cpu class="h-3.5 w-3.5 text-primary/80" :stroke-width="1.75" />
            <span class="text-base-content/85">{{ t('toolbar.nvenc') }}</span>
            <input
              v-model="store.useNvenc"
              type="checkbox"
              class="toggle toggle-primary toggle-xs"
              :disabled="store.isBusy"
            />
          </label>

          <div class="flex items-center gap-1">
            <button
              type="button"
              class="btn btn-xs btn-soft btn-primary gap-1"
              :disabled="store.isBusy"
              @click="store.runRenderMain()"
            >
              <Film class="h-3.5 w-3.5" :stroke-width="1.75" />
              <span>{{ t('toolbar.renderMain') }}</span>
            </button>

            <button
              type="button"
              class="btn btn-xs btn-soft btn-accent gap-1"
              :disabled="store.isBusy || shortsCount === 0"
              @click="store.runRenderShorts()"
            >
              <Smartphone class="h-3.5 w-3.5" :stroke-width="1.75" />
              <span>{{ t('toolbar.renderShorts') }}</span>
              <span v-if="shortsCount > 0" class="badge badge-xs badge-accent font-bold">
                {{ shortsCount }}
              </span>
            </button>

            <button
              type="button"
              class="btn btn-xs btn-studio-primary gap-1 font-semibold"
              :disabled="store.isBusy"
              @click="store.runRenderAll()"
            >
              <Play class="h-3 w-3 fill-current" :stroke-width="2" />
              <span>{{ t('toolbar.renderAll') }}</span>
            </button>

            <button
              v-if="store.lastRenderSummary"
              type="button"
              class="btn btn-xs btn-ghost btn-square text-success hover:bg-success/15"
              :title="t('toolbar.openOutput')"
              :aria-label="t('toolbar.openOutput')"
              @click="store.openPath(store.lastRenderSummary.output_path)"
            >
              <ExternalLink class="h-3.5 w-3.5" :stroke-width="1.75" />
            </button>
          </div>

          <button
            v-if="store.isBusy"
            type="button"
            class="btn btn-xs btn-error btn-outline gap-1"
            @click="store.cancelJob()"
          >
            <Square class="h-3 w-3 fill-current" :stroke-width="2" />
            <span>{{ t('toolbar.cancelJob') }}</span>
          </button>
        </template>

        <!-- Opaque DE/EN Language Switcher Dropdown -->
        <details ref="langDropdownRef" class="dropdown dropdown-end">
          <summary
            class="btn btn-xs btn-ghost list-none gap-1.5 border border-base-content/15 bg-base-100/50 text-base-content/90"
            :aria-label="t('toolbar.language')"
          >
            <Globe class="h-3.5 w-3.5 text-primary" :stroke-width="1.75" />
            <span class="font-semibold uppercase">{{ locale }}</span>
          </summary>
          <ul
            class="dropdown-content menu z-50 mt-1.5 w-36 rounded-box border border-base-content/15 bg-base-200 p-1 shadow-2xl"
          >
            <li v-for="loc in availableLocales" :key="loc.code">
              <button
                type="button"
                class="flex items-center justify-between text-xs"
                :class="locale === loc.code ? 'bg-primary/20 font-semibold text-primary' : ''"
                @click="handleSelectLocale(loc.code)"
              >
                <span>{{ loc.name }}</span>
                <Check v-if="locale === loc.code" class="h-3.5 w-3.5" :stroke-width="2" />
              </button>
            </li>
          </ul>
        </details>
      </div>
    </div>

    <!-- Live Job Progress Bar -->
    <div
      v-if="store.isBusy"
      class="flex items-center gap-3 border-t border-primary/20 bg-base-100/75 px-3 py-1.5 text-xs"
      aria-live="polite"
    >
      <span class="shrink-0 font-medium text-primary">
        {{ store.busyLabel || store.progress?.phase || '...' }}
      </span>
      <span
        v-if="store.progress?.current_item"
        class="max-w-64 truncate font-mono text-[11px] text-base-content/65"
      >
        {{ store.progress.current_item }}
      </span>
      <progress
        class="progress progress-primary h-1.5 flex-1"
        :value="store.progress ? progressPercent : undefined"
        max="100"
      ></progress>
      <span class="w-10 shrink-0 text-right font-mono text-[11px] text-base-content/80">
        {{ progressPercent }}%
      </span>
    </div>
  </header>
</template>
