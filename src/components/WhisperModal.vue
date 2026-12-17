<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import {
  CheckCircle2,
  Download,
  FolderOpen,
  Mic,
  Sparkles,
  TriangleAlert,
  X,
} from 'lucide-vue-next';
import { useI18n } from '@/i18n';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import type { WhisperModelSize } from '@/types/storyboard';

const { t } = useI18n();
const store = useStoryforgeStore();

const dialogRef = ref<HTMLDialogElement | null>(null);
const downloadingModel = ref<WhisperModelSize | null>(null);
const selectedModel = ref<WhisperModelSize>('base');
const selectedLanguage = ref<string>('auto');
const minPauseSec = ref<number>(1.2);

interface ModelRow {
  size: WhisperModelSize;
  nameKey: string;
  sizeKey: string;
}

const MODEL_ROWS: readonly ModelRow[] = [
  { size: 'tiny', nameKey: 'whisper.tinyName', sizeKey: 'whisper.tinySize' },
  { size: 'base', nameKey: 'whisper.baseName', sizeKey: 'whisper.baseSize' },
  { size: 'small', nameKey: 'whisper.smallName', sizeKey: 'whisper.smallSize' },
];

const installedSet = computed<Set<WhisperModelSize>>(
  () => new Set(store.whisperStatus?.installed_models ?? []),
);

const canRunAnalyze = computed<boolean>(() => {
  if (!store.hasEpisode || store.isBusy) {
    return false;
  }
  const voPath = store.storyboard?.voiceover.path.trim() ?? '';
  return voPath.length > 0;
});

watch(
  () => store.whisperModalOpen,
  (open) => {
    const dialog = dialogRef.value;
    if (!dialog) {
      return;
    }
    if (open && !dialog.open) {
      const installed = store.whisperStatus?.installed_models ?? [];
      if (installed.length > 0 && !installed.includes(selectedModel.value)) {
        selectedModel.value = installed[0] ?? 'base';
      }
      dialog.showModal();
    } else if (!open && dialog.open) {
      dialog.close();
    }
  },
);

function handleDialogClose(): void {
  if (store.whisperModalOpen) {
    store.whisperModalOpen = false;
  }
}

function closeModal(): void {
  store.whisperModalOpen = false;
}

async function handleDownload(size: WhisperModelSize): Promise<void> {
  downloadingModel.value = size;
  try {
    const ok = await store.downloadModel(size);
    if (ok) {
      selectedModel.value = size;
    }
  } finally {
    downloadingModel.value = null;
  }
}

async function handleRunAnalyze(): Promise<void> {
  closeModal();
  const safePause =
    Number.isFinite(minPauseSec.value) && minPauseSec.value > 0 ? minPauseSec.value : 1.2;
  await store.runAnalyze(selectedModel.value, selectedLanguage.value, safePause);
}
</script>

<template>
  <dialog id="whisper-setup-modal" ref="dialogRef" class="modal" @close="handleDialogClose">
    <div class="modal-box glass-panel-strong max-w-lg border border-base-content/15 p-5">
      <div class="flex items-start justify-between gap-3">
        <div class="flex items-center gap-2.5">
          <span
            class="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-primary/15 text-primary"
          >
            <Mic class="h-4.5 w-4.5" :stroke-width="1.75" />
          </span>
          <div>
            <h3 class="text-base font-semibold text-base-content">{{ t('whisper.title') }}</h3>
            <p class="text-xs text-base-content/60">whisper.cpp / GGML</p>
          </div>
        </div>
        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square"
          :aria-label="t('app.close')"
          @click="closeModal"
        >
          <X class="h-4 w-4" :stroke-width="1.75" />
        </button>
      </div>

      <!-- Binary & models directory status -->
      <div class="mt-4 space-y-2.5 rounded-xl border border-base-content/10 bg-base-100/50 p-3">
        <div class="flex items-center justify-between gap-2 text-xs">
          <span class="font-medium text-base-content/80">{{ t('whisper.binaryLabel') }}</span>
          <span
            v-if="store.whisperStatus?.binary_available"
            class="badge badge-soft badge-success badge-sm gap-1"
          >
            <CheckCircle2 class="h-3 w-3" :stroke-width="2" />
            {{ t('whisper.binaryFound') }}
          </span>
          <span v-else class="badge badge-soft badge-warning badge-sm gap-1">
            <TriangleAlert class="h-3 w-3" :stroke-width="2" />
            {{ t('whisper.binaryMissing') }}
          </span>
        </div>

        <p
          v-if="store.whisperStatus?.binary_path"
          class="truncate rounded-md bg-base-200/70 px-2 py-1 font-mono text-[11px] text-base-content/70"
          :title="store.whisperStatus.binary_path"
        >
          {{ store.whisperStatus.binary_path }}
        </p>

        <div class="flex items-center justify-between gap-2 pt-1 text-xs">
          <div class="min-w-0 flex-1">
            <div class="font-medium text-base-content/75">{{ t('whisper.modelsDir') }}</div>
            <p
              class="truncate font-mono text-[11px] text-base-content/55"
              :title="store.whisperStatus?.models_dir ?? ''"
            >
              {{ store.whisperStatus?.models_dir || '—' }}
            </p>
          </div>
          <button
            v-if="store.whisperStatus?.models_dir"
            type="button"
            class="btn btn-ghost btn-xs shrink-0"
            :title="t('whisper.modelsDir')"
            @click="store.openPath(store.whisperStatus.models_dir)"
          >
            <FolderOpen class="h-3.5 w-3.5" :stroke-width="1.75" />
          </button>
        </div>
      </div>

      <!-- GGML models list -->
      <div class="mt-4">
        <h4 class="mb-2 text-xs font-semibold tracking-wide text-base-content/70 uppercase">
          {{ t('whisper.modelsHeading') }}
        </h4>
        <div class="space-y-2">
          <div
            v-for="row in MODEL_ROWS"
            :key="row.size"
            class="flex items-center justify-between gap-3 rounded-xl border border-base-content/10 bg-base-100/40 px-3 py-2.5"
          >
            <div class="min-w-0">
              <div class="flex items-center gap-2">
                <span class="text-sm font-medium text-base-content">{{ t(row.nameKey) }}</span>
                <span class="font-mono text-[11px] text-base-content/50"
                  >ggml-{{ row.size }}.bin</span
                >
              </div>
              <p class="text-xs text-base-content/60">{{ t(row.sizeKey) }}</p>
            </div>

            <span
              v-if="installedSet.has(row.size)"
              class="badge badge-soft badge-success badge-sm shrink-0 gap-1"
            >
              <CheckCircle2 class="h-3 w-3" :stroke-width="2" />
              {{ t('whisper.installed') }}
            </span>
            <button
              v-else
              type="button"
              class="btn btn-primary btn-xs shrink-0 gap-1.5"
              :disabled="store.isBusy"
              @click="handleDownload(row.size)"
            >
              <Download class="h-3.5 w-3.5" :stroke-width="1.75" />
              <span>
                {{
                  downloadingModel === row.size ? t('whisper.downloading') : t('whisper.download')
                }}
              </span>
            </button>
          </div>
        </div>
      </div>

      <!-- Quick analyze settings when an episode is loaded -->
      <div
        v-if="store.hasEpisode"
        class="mt-4 space-y-3 rounded-xl border border-primary/20 bg-primary/5 p-3"
      >
        <h4 class="text-xs font-semibold tracking-wide text-primary uppercase">
          {{ t('whisper.analyzeSettings') }}
        </h4>
        <div class="grid grid-cols-3 gap-2">
          <label class="flex flex-col gap-1 text-xs">
            <span class="text-base-content/75">{{ t('whisper.modelLabel') }}</span>
            <select v-model="selectedModel" class="select select-xs bg-base-200/80">
              <option value="tiny">{{ t('whisper.tinyName') }}</option>
              <option value="base">{{ t('whisper.baseName') }}</option>
              <option value="small">{{ t('whisper.smallName') }}</option>
            </select>
          </label>
          <label class="flex flex-col gap-1 text-xs">
            <span class="text-base-content/75">{{ t('whisper.languageLabel') }}</span>
            <select v-model="selectedLanguage" class="select select-xs bg-base-200/80">
              <option value="auto">{{ t('whisper.languageAuto') }}</option>
              <option value="de">{{ t('whisper.languageDe') }}</option>
              <option value="en">{{ t('whisper.languageEn') }}</option>
            </select>
          </label>
          <label class="flex flex-col gap-1 text-xs">
            <span class="text-base-content/75">{{ t('whisper.minPauseLabel') }}</span>
            <input
              v-model.number="minPauseSec"
              type="number"
              min="0.3"
              max="10"
              step="0.1"
              class="input input-xs bg-base-200/80"
            />
          </label>
        </div>

        <button
          type="button"
          class="btn btn-sm btn-studio-primary w-full gap-2 font-semibold"
          :disabled="!canRunAnalyze"
          @click="handleRunAnalyze"
        >
          <Sparkles class="h-4 w-4" :stroke-width="1.75" />
          <span>{{ t('whisper.runAnalyze') }}</span>
        </button>
      </div>

      <div class="modal-action mt-4">
        <button type="button" class="btn btn-sm btn-ghost" @click="closeModal">
          {{ t('app.close') }}
        </button>
      </div>
    </div>

    <form method="dialog" class="modal-backdrop">
      <button type="submit">{{ t('app.close') }}</button>
    </form>
  </dialog>
</template>
