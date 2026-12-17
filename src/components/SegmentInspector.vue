<script setup lang="ts">
import { computed, onUnmounted, ref } from 'vue';
import {
  AlertCircle,
  AlertTriangle,
  CheckCircle2,
  Copy,
  Film,
  FolderOpen,
  Image as ImageIcon,
  Play,
  Plus,
  RefreshCw,
  Save,
  Trash2,
} from 'lucide-vue-next';
import { useI18n } from '@/i18n';
import { importMediaAssets, isTauriRuntime, pickMediaFiles } from '@/services/api';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import {
  formatTimecode,
  type ClipSegment,
  type ImageSegment,
  type InspectorTab,
  type KenBurnsZoom,
  type SubtitleStyle,
} from '@/types/storyboard';

const { t } = useI18n();
const store = useStoryforgeStore();

const isSaving = ref<boolean>(false);
let autoSaveTimer: ReturnType<typeof setTimeout> | null = null;

const SPEED_PRESETS: readonly number[] = [0.5, 0.75, 1.0, 1.5];

const selectedClip = computed<ClipSegment | null>(() => {
  const seg = store.selectedSegment;
  return seg && seg.type === 'clip' ? seg : null;
});

const selectedImage = computed<ImageSegment | null>(() => {
  const seg = store.selectedSegment;
  return seg && seg.type === 'image' ? seg : null;
});

const shortsList = computed(() => store.storyboard?.shorts ?? []);

const validationIssues = computed(() => store.validation?.issues ?? []);

const deltaFormatted = computed<string>(() => {
  const delta = store.validation?.delta_sec;
  if (delta === null || delta === undefined || !Number.isFinite(delta)) {
    return '—';
  }
  const sign = delta > 0 ? '+' : '';
  return `${sign}${delta.toFixed(2)}s`;
});

const isDeltaHealthy = computed<boolean>(() => {
  const delta = store.validation?.delta_sec;
  if (delta === null || delta === undefined || !Number.isFinite(delta)) {
    return true;
  }
  return Math.abs(delta) <= 0.5 || Boolean(store.storyboard?.auto_fit_last);
});

function setTab(tab: InspectorTab): void {
  store.inspectorTab = tab;
}

function scheduleAutoSave(): void {
  store.isDirty = true;
  if (!isTauriRuntime()) {
    return;
  }
  if (autoSaveTimer !== null) {
    clearTimeout(autoSaveTimer);
  }
  autoSaveTimer = setTimeout(() => {
    autoSaveTimer = null;
    void saveNow();
  }, 750);
}

async function saveNow(): Promise<void> {
  if (!store.hasEpisode || isSaving.value) {
    return;
  }
  if (autoSaveTimer !== null) {
    clearTimeout(autoSaveTimer);
    autoSaveTimer = null;
  }
  isSaving.value = true;
  try {
    await store.saveCurrentStoryboard();
  } finally {
    isSaving.value = false;
  }
}

function patchClip(patch: Partial<ClipSegment>): void {
  if (!selectedClip.value) {
    return;
  }
  store.updateSegment(selectedClip.value.id, patch);
  scheduleAutoSave();
}

function patchImage(patch: Partial<ImageSegment>): void {
  if (!selectedImage.value) {
    return;
  }
  store.updateSegment(selectedImage.value.id, patch);
  scheduleAutoSave();
}

function parseOptionalNumber(event: Event): number | null {
  const input = event.target as HTMLInputElement | null;
  if (!input) {
    return null;
  }
  const raw = input.value.trim();
  if (raw.length === 0) {
    return null;
  }
  const parsed = Number.parseFloat(raw);
  return Number.isFinite(parsed) && parsed >= 0 ? parsed : null;
}

function parseNumberOrDefault(event: Event, fallback: number): number {
  const input = event.target as HTMLInputElement | null;
  if (!input) {
    return fallback;
  }
  const parsed = Number.parseFloat(input.value);
  return Number.isFinite(parsed) ? parsed : fallback;
}

async function browseSegmentAsset(): Promise<void> {
  const seg = store.selectedSegment;
  if (!seg || !store.episodeDir) {
    return;
  }
  try {
    const picked = await pickMediaFiles({
      multiple: false,
      kind: seg.type === 'clip' ? 'video' : 'image',
    });
    const firstPath = picked[0];
    if (!firstPath) {
      return;
    }
    const imported = await importMediaAssets(store.episodeDir, [firstPath]);
    const asset = imported[0];
    if (!asset) {
      return;
    }
    if (seg.type === 'clip') {
      patchClip({ path: asset.relative_path });
    } else {
      patchImage({ path: asset.relative_path });
    }
  } catch (err) {
    store.errorMessage = err instanceof Error ? err.message : String(err);
  }
}

async function browseAudioAsset(target: 'voiceover' | 'music'): Promise<void> {
  if (!store.episodeDir || !store.storyboard) {
    return;
  }
  try {
    const picked = await pickMediaFiles({ multiple: false, kind: 'audio' });
    const firstPath = picked[0];
    if (!firstPath) {
      return;
    }
    const imported = await importMediaAssets(store.episodeDir, [firstPath]);
    const asset = imported[0];
    if (!asset) {
      return;
    }
    if (target === 'voiceover') {
      store.storyboard.voiceover.path = asset.relative_path;
    } else {
      store.storyboard.music.path = asset.relative_path;
      store.storyboard.music.enabled = true;
    }
    scheduleAutoSave();
  } catch (err) {
    store.errorMessage = err instanceof Error ? err.message : String(err);
  }
}

function handleDuplicateSelected(): void {
  if (!store.selectedSegment) {
    return;
  }
  store.duplicateSegment(store.selectedSegment.id);
  scheduleAutoSave();
}

function handleDeleteSelected(): void {
  if (!store.selectedSegment) {
    return;
  }
  store.removeSegment(store.selectedSegment.id);
  scheduleAutoSave();
}

function handleAddShort(): void {
  store.addShort();
  scheduleAutoSave();
}

function handleShortStyleChange(index: number, event: Event): void {
  const select = event.target as HTMLSelectElement | null;
  if (!select) {
    return;
  }
  const val = select.value;
  const style: SubtitleStyle | null = val === 'karaoke' || val === 'classic' ? val : null;
  store.updateShort(index, { subtitle_style: style });
  scheduleAutoSave();
}

function setShortBoundaryFromPlayhead(index: number, boundary: 'start_sec' | 'end_sec'): void {
  const rounded = Math.round(store.currentTimeSec * 100) / 100;
  store.updateShort(index, { [boundary]: rounded });
  scheduleAutoSave();
}

function handleRemoveShort(index: number): void {
  store.removeShort(index);
  scheduleAutoSave();
}

onUnmounted(() => {
  if (autoSaveTimer !== null) {
    clearTimeout(autoSaveTimer);
    autoSaveTimer = null;
  }
});
</script>

<template>
  <aside
    class="glass-panel-strong flex w-88 shrink-0 flex-col border-l border-base-content/10 min-h-0"
  >
    <!-- 4-Tab Header -->
    <div class="shrink-0 border-b border-base-content/10 p-2">
      <div role="tablist" class="tabs tabs-box tabs-xs grid grid-cols-4 bg-base-100/65 p-1">
        <button
          role="tab"
          type="button"
          class="tab px-1 text-[11px]"
          :class="store.inspectorTab === 'segment' ? 'tab-active font-semibold text-primary' : ''"
          @click="setTab('segment')"
        >
          {{ t('inspector.tabs.segment') }}
        </button>

        <button
          role="tab"
          type="button"
          class="tab px-1 text-[11px]"
          :class="store.inspectorTab === 'audio' ? 'tab-active font-semibold text-primary' : ''"
          @click="setTab('audio')"
        >
          {{ t('inspector.tabs.audio') }}
        </button>

        <button
          role="tab"
          type="button"
          class="tab gap-1 px-1 text-[11px]"
          :class="store.inspectorTab === 'shorts' ? 'tab-active font-semibold text-accent' : ''"
          @click="setTab('shorts')"
        >
          <span>{{ t('inspector.tabs.shorts') }}</span>
          <span v-if="shortsList.length > 0" class="badge badge-xs badge-soft badge-accent">
            {{ shortsList.length }}
          </span>
        </button>

        <button
          role="tab"
          type="button"
          class="tab gap-1 px-1 text-[11px]"
          :class="
            store.inspectorTab === 'validation' ? 'tab-active font-semibold text-primary' : ''
          "
          @click="setTab('validation')"
        >
          <span>{{ t('inspector.tabs.validation') }}</span>
          <span
            v-if="store.validation"
            class="h-1.5 w-1.5 rounded-full"
            :class="store.validation.valid ? 'bg-success' : 'bg-error'"
            aria-hidden="true"
          />
        </button>
      </div>
    </div>

    <!-- Scrollable Tab Body -->
    <div class="studio-scroll min-h-0 flex-1 overflow-y-auto p-3">
      <!-- TAB 1: SEGMENT -->
      <div v-if="store.inspectorTab === 'segment'" class="space-y-3">
        <div
          v-if="!store.selectedSegment"
          class="rounded-xl border border-dashed border-base-content/15 bg-base-100/35 p-4 text-center text-xs text-base-content/60"
        >
          {{ t('inspector.segment.emptySelection') }}
        </div>

        <template v-else>
          <!-- Segment Header -->
          <div class="flex items-center justify-between gap-2">
            <div class="flex items-center gap-2">
              <span
                class="badge badge-sm gap-1 font-semibold"
                :class="
                  store.selectedSegment.type === 'clip'
                    ? 'badge-soft badge-primary'
                    : 'badge-soft badge-accent'
                "
              >
                <Film
                  v-if="store.selectedSegment.type === 'clip'"
                  class="h-3 w-3"
                  :stroke-width="2"
                />
                <ImageIcon v-else class="h-3 w-3" :stroke-width="2" />
                {{
                  store.selectedSegment.type === 'clip'
                    ? t('inspector.segment.typeClip')
                    : t('inspector.segment.typeImage')
                }}
              </span>
              <span class="font-mono text-[11px] text-base-content/55">
                {{ store.selectedSegment.id }}
              </span>
            </div>

            <div class="flex items-center gap-1">
              <button
                type="button"
                class="btn btn-ghost btn-xs btn-square"
                :title="t('inspector.segment.duplicate')"
                @click="handleDuplicateSelected"
              >
                <Copy class="h-3.5 w-3.5" :stroke-width="1.75" />
              </button>
              <button
                type="button"
                class="btn btn-ghost btn-xs btn-square text-error hover:bg-error/15"
                :title="t('inspector.segment.delete')"
                @click="handleDeleteSelected"
              >
                <Trash2 class="h-3.5 w-3.5" :stroke-width="1.75" />
              </button>
            </div>
          </div>

          <!-- Label -->
          <label class="flex flex-col gap-1 text-xs">
            <span class="font-medium text-base-content/75">{{ t('inspector.segment.label') }}</span>
            <input
              type="text"
              class="input input-xs w-full bg-base-100/60"
              :value="store.selectedSegment.label"
              @input="
                store.selectedSegment.type === 'clip'
                  ? patchClip({ label: ($event.target as HTMLInputElement).value })
                  : patchImage({ label: ($event.target as HTMLInputElement).value })
              "
            />
          </label>

          <!-- Path + Picker -->
          <label class="flex flex-col gap-1 text-xs">
            <span class="font-medium text-base-content/75">{{ t('inspector.segment.path') }}</span>
            <div class="flex gap-1.5">
              <input
                type="text"
                class="input input-xs min-w-0 flex-1 bg-base-100/60 font-mono text-[11px]"
                :value="store.selectedSegment.path"
                @change="
                  store.selectedSegment.type === 'clip'
                    ? patchClip({ path: ($event.target as HTMLInputElement).value })
                    : patchImage({ path: ($event.target as HTMLInputElement).value })
                "
              />
              <button
                type="button"
                class="btn btn-xs btn-outline shrink-0 border-base-content/20"
                :title="t('inspector.segment.pickAsset')"
                @click="browseSegmentAsset"
              >
                <FolderOpen class="h-3.5 w-3.5" :stroke-width="1.75" />
              </button>
            </div>
          </label>

          <!-- Clip-specific controls -->
          <template v-if="selectedClip">
            <label class="flex flex-col gap-1 text-xs">
              <span class="font-medium text-base-content/75">
                {{ t('inspector.segment.durationSec') }}
              </span>
              <input
                type="number"
                min="0.1"
                step="0.1"
                class="input input-xs w-full bg-base-100/60 font-mono"
                :placeholder="t('inspector.segment.durationPlaceholder')"
                :value="selectedClip.duration_sec ?? ''"
                @input="patchClip({ duration_sec: parseOptionalNumber($event) })"
              />
            </label>

            <div class="grid grid-cols-2 gap-2">
              <label class="flex flex-col gap-1 text-xs">
                <span class="font-medium text-base-content/75">{{
                  t('inspector.segment.inSec')
                }}</span>
                <input
                  type="number"
                  min="0"
                  step="0.1"
                  class="input input-xs w-full bg-base-100/60 font-mono"
                  :value="selectedClip.in_sec"
                  @input="patchClip({ in_sec: Math.max(0, parseNumberOrDefault($event, 0)) })"
                />
              </label>

              <label class="flex flex-col gap-1 text-xs">
                <span class="font-medium text-base-content/75">{{
                  t('inspector.segment.outSec')
                }}</span>
                <input
                  type="number"
                  min="0"
                  step="0.1"
                  class="input input-xs w-full bg-base-100/60 font-mono"
                  :placeholder="t('inspector.segment.outPlaceholder')"
                  :value="selectedClip.out_sec ?? ''"
                  @input="patchClip({ out_sec: parseOptionalNumber($event) })"
                />
              </label>
            </div>

            <!-- Speed slider + presets -->
            <div class="space-y-1.5 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5">
              <div class="flex items-center justify-between text-xs">
                <span class="font-medium text-base-content/80">
                  {{ t('inspector.segment.speed', { value: selectedClip.speed.toFixed(2) }) }}
                </span>
                <div class="flex gap-1">
                  <button
                    v-for="preset in SPEED_PRESETS"
                    :key="preset"
                    type="button"
                    class="btn btn-xs h-5 min-h-0 px-1.5 font-mono text-[10px]"
                    :class="
                      Math.abs(selectedClip.speed - preset) < 0.01
                        ? 'btn-primary'
                        : 'btn-ghost text-base-content/70'
                    "
                    @click="patchClip({ speed: preset })"
                  >
                    {{ preset }}x
                  </button>
                </div>
              </div>
              <input
                type="range"
                min="0.25"
                max="2.0"
                step="0.05"
                class="range range-primary range-xs w-full"
                :value="selectedClip.speed"
                @input="patchClip({ speed: parseNumberOrDefault($event, 1) })"
              />
            </div>

            <!-- Loop & Mute toggles -->
            <div class="space-y-2 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5">
              <label class="flex cursor-pointer items-center justify-between gap-2 text-xs">
                <span class="text-base-content/85">{{ t('inspector.segment.loop') }}</span>
                <input
                  type="checkbox"
                  class="toggle toggle-primary toggle-xs"
                  :checked="selectedClip.loop"
                  @change="patchClip({ loop: ($event.target as HTMLInputElement).checked })"
                />
              </label>

              <label class="flex cursor-pointer items-center justify-between gap-2 text-xs">
                <span class="text-base-content/85">{{ t('inspector.segment.mute') }}</span>
                <input
                  type="checkbox"
                  class="toggle toggle-primary toggle-xs"
                  :checked="selectedClip.mute"
                  @change="patchClip({ mute: ($event.target as HTMLInputElement).checked })"
                />
              </label>

              <div v-if="!selectedClip.mute" class="pt-1">
                <div class="mb-1 flex items-center justify-between text-xs">
                  <span class="text-base-content/75">{{ t('inspector.segment.audioGainDb') }}</span>
                  <span class="font-mono text-primary"
                    >{{ selectedClip.audio_gain_db.toFixed(1) }} dB</span
                  >
                </div>
                <input
                  type="range"
                  min="-36"
                  max="12"
                  step="0.5"
                  class="range range-primary range-xs w-full"
                  :value="selectedClip.audio_gain_db"
                  @input="patchClip({ audio_gain_db: parseNumberOrDefault($event, 0) })"
                />
              </div>
            </div>
          </template>

          <!-- Image-specific controls -->
          <template v-else-if="selectedImage">
            <label class="flex flex-col gap-1 text-xs">
              <span class="font-medium text-base-content/75">
                {{ t('inspector.segment.durationSec') }}
              </span>
              <input
                type="number"
                min="0.5"
                step="0.5"
                class="input input-xs w-full bg-base-100/60 font-mono"
                :value="selectedImage.duration_sec"
                @input="
                  patchImage({ duration_sec: Math.max(0.1, parseNumberOrDefault($event, 6)) })
                "
              />
            </label>

            <div class="space-y-1.5">
              <span class="text-xs font-medium text-base-content/75">
                {{ t('inspector.segment.zoom') }}
              </span>
              <div class="grid grid-cols-3 gap-1">
                <button
                  v-for="zoomOpt in [
                    'in',
                    'out',
                    'none',
                  ] as const satisfies readonly KenBurnsZoom[]"
                  :key="zoomOpt"
                  type="button"
                  class="btn btn-xs"
                  :class="
                    selectedImage.zoom === zoomOpt
                      ? 'btn-accent font-semibold'
                      : 'btn-ghost border border-base-content/10 bg-base-100/45'
                  "
                  @click="patchImage({ zoom: zoomOpt })"
                >
                  {{
                    zoomOpt === 'in'
                      ? t('inspector.segment.zoomIn')
                      : zoomOpt === 'out'
                        ? t('inspector.segment.zoomOut')
                        : t('inspector.segment.zoomNone')
                  }}
                </button>
              </div>
            </div>
          </template>
        </template>
      </div>

      <!-- TAB 2: AUDIO & SUBS -->
      <div v-else-if="store.inspectorTab === 'audio' && store.storyboard" class="space-y-3">
        <!-- Voiceover -->
        <div class="space-y-2 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5">
          <h4 class="text-xs font-semibold text-primary">
            {{ t('inspector.audio.voiceoverTitle') }}
          </h4>
          <label class="flex flex-col gap-1 text-xs">
            <span class="text-base-content/75">{{ t('inspector.audio.voiceoverPath') }}</span>
            <div class="flex gap-1.5">
              <input
                v-model="store.storyboard.voiceover.path"
                type="text"
                class="input input-xs min-w-0 flex-1 bg-base-200/70 font-mono text-[11px]"
                @input="scheduleAutoSave()"
              />
              <button
                type="button"
                class="btn btn-xs btn-outline shrink-0 border-base-content/20"
                :title="t('inspector.audio.pickAudio')"
                @click="browseAudioAsset('voiceover')"
              >
                <FolderOpen class="h-3.5 w-3.5" :stroke-width="1.75" />
              </button>
            </div>
          </label>
          <div>
            <div class="mb-1 flex items-center justify-between text-xs">
              <span class="text-base-content/75">{{ t('inspector.audio.voiceoverGainDb') }}</span>
              <span class="font-mono text-primary">
                {{ store.storyboard.voiceover.gain_db.toFixed(1) }} dB
              </span>
            </div>
            <input
              v-model.number="store.storyboard.voiceover.gain_db"
              type="range"
              min="-24"
              max="12"
              step="0.5"
              class="range range-primary range-xs w-full"
              @input="scheduleAutoSave()"
            />
          </div>
        </div>

        <!-- Background Music -->
        <div class="space-y-2 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5">
          <div class="flex items-center justify-between">
            <h4 class="text-xs font-semibold text-secondary">
              {{ t('inspector.audio.musicTitle') }}
            </h4>
            <input
              v-model="store.storyboard.music.enabled"
              type="checkbox"
              class="toggle toggle-primary toggle-xs"
              :aria-label="t('inspector.audio.musicEnabled')"
              @change="scheduleAutoSave()"
            />
          </div>

          <label class="flex flex-col gap-1 text-xs">
            <span class="text-base-content/75">{{ t('inspector.audio.musicPath') }}</span>
            <div class="flex gap-1.5">
              <input
                v-model="store.storyboard.music.path"
                type="text"
                class="input input-xs min-w-0 flex-1 bg-base-200/70 font-mono text-[11px]"
                @input="scheduleAutoSave()"
              />
              <button
                type="button"
                class="btn btn-xs btn-outline shrink-0 border-base-content/20"
                :title="t('inspector.audio.pickAudio')"
                @click="browseAudioAsset('music')"
              >
                <FolderOpen class="h-3.5 w-3.5" :stroke-width="1.75" />
              </button>
            </div>
          </label>

          <div>
            <div class="mb-1 flex items-center justify-between text-xs">
              <span class="text-base-content/75">{{ t('inspector.audio.musicGainDb') }}</span>
              <span class="font-mono text-secondary">
                {{ store.storyboard.music.gain_db.toFixed(1) }} dB
              </span>
            </div>
            <input
              v-model.number="store.storyboard.music.gain_db"
              type="range"
              min="-36"
              max="6"
              step="0.5"
              class="range range-secondary range-xs w-full"
              @input="scheduleAutoSave()"
            />
          </div>

          <div class="grid grid-cols-3 gap-1.5">
            <label class="flex flex-col gap-0.5 text-[11px]">
              <span class="truncate text-base-content/70">{{
                t('inspector.audio.fadeInSec')
              }}</span>
              <input
                v-model.number="store.storyboard.music.fade_in_sec"
                type="number"
                min="0"
                step="0.25"
                class="input input-xs bg-base-200/70 font-mono"
                @input="scheduleAutoSave()"
              />
            </label>
            <label class="flex flex-col gap-0.5 text-[11px]">
              <span class="truncate text-base-content/70">{{
                t('inspector.audio.fadeOutSec')
              }}</span>
              <input
                v-model.number="store.storyboard.music.fade_out_sec"
                type="number"
                min="0"
                step="0.25"
                class="input input-xs bg-base-200/70 font-mono"
                @input="scheduleAutoSave()"
              />
            </label>
            <label class="flex flex-col gap-0.5 text-[11px]">
              <span class="truncate text-base-content/70">
                {{ t('inspector.audio.crossfadeSec') }}
              </span>
              <input
                v-model.number="store.storyboard.music.crossfade_sec"
                type="number"
                min="0"
                step="0.25"
                class="input input-xs bg-base-200/70 font-mono"
                @input="scheduleAutoSave()"
              />
            </label>
          </div>

          <!-- Ducking Controls -->
          <div class="mt-2 space-y-2 border-t border-base-content/10 pt-2">
            <div class="flex items-center justify-between">
              <span class="text-xs font-semibold text-accent">
                {{ t('inspector.audio.duckingTitle') }}
              </span>
              <input
                v-model="store.storyboard.music.ducking.enabled"
                type="checkbox"
                class="toggle toggle-accent toggle-xs"
                :aria-label="t('inspector.audio.duckingEnabled')"
                @change="scheduleAutoSave()"
              />
            </div>

            <div>
              <div class="mb-1 flex items-center justify-between text-xs">
                <span class="text-base-content/75">{{ t('inspector.audio.duckDb') }}</span>
                <span class="font-mono text-accent">
                  {{ store.storyboard.music.ducking.duck_db.toFixed(1) }} dB
                </span>
              </div>
              <input
                v-model.number="store.storyboard.music.ducking.duck_db"
                type="range"
                min="-30"
                max="0"
                step="0.5"
                class="range range-accent range-xs w-full"
                @input="scheduleAutoSave()"
              />
            </div>

            <div class="grid grid-cols-2 gap-1.5">
              <label class="flex flex-col gap-0.5 text-[11px]">
                <span class="text-base-content/70">{{ t('inspector.audio.leadInSec') }}</span>
                <input
                  v-model.number="store.storyboard.music.ducking.lead_in_sec"
                  type="number"
                  min="0"
                  step="0.05"
                  class="input input-xs bg-base-200/70 font-mono"
                  @input="scheduleAutoSave()"
                />
              </label>
              <label class="flex flex-col gap-0.5 text-[11px]">
                <span class="text-base-content/70">{{ t('inspector.audio.tailOutSec') }}</span>
                <input
                  v-model.number="store.storyboard.music.ducking.tail_out_sec"
                  type="number"
                  min="0"
                  step="0.05"
                  class="input input-xs bg-base-200/70 font-mono"
                  @input="scheduleAutoSave()"
                />
              </label>
              <label class="flex flex-col gap-0.5 text-[11px]">
                <span class="text-base-content/70">{{ t('inspector.audio.rampSec') }}</span>
                <input
                  v-model.number="store.storyboard.music.ducking.ramp_sec"
                  type="number"
                  min="0"
                  step="0.05"
                  class="input input-xs bg-base-200/70 font-mono"
                  @input="scheduleAutoSave()"
                />
              </label>
              <label class="flex flex-col gap-0.5 text-[11px]">
                <span class="text-base-content/70">{{ t('inspector.audio.minGapBridgeSec') }}</span>
                <input
                  v-model.number="store.storyboard.music.ducking.min_gap_bridge_sec"
                  type="number"
                  min="0"
                  step="0.1"
                  class="input input-xs bg-base-200/70 font-mono"
                  @input="scheduleAutoSave()"
                />
              </label>
            </div>
          </div>
        </div>

        <!-- Subtitles -->
        <div class="space-y-2 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5">
          <h4 class="text-xs font-semibold text-base-content">
            {{ t('inspector.audio.subtitlesTitle') }}
          </h4>

          <label class="flex flex-col gap-1 text-xs">
            <span class="text-base-content/75">{{ t('inspector.audio.subtitleStyle') }}</span>
            <select
              v-model="store.storyboard.subtitles.style"
              class="select select-xs w-full bg-base-200/80"
              @change="scheduleAutoSave()"
            >
              <option value="karaoke">{{ t('inspector.audio.styleKaraoke') }}</option>
              <option value="classic">{{ t('inspector.audio.styleClassic') }}</option>
            </select>
          </label>

          <div class="grid grid-cols-2 gap-2">
            <label class="flex flex-col gap-0.5 text-[11px]">
              <span class="text-base-content/70">{{ t('inspector.audio.wordsPerChunk') }}</span>
              <input
                v-model.number="store.storyboard.subtitles.words_per_chunk"
                type="number"
                min="2"
                max="4"
                step="1"
                class="input input-xs bg-base-200/70 font-mono"
                @input="scheduleAutoSave()"
              />
            </label>
            <label class="flex flex-col gap-0.5 text-[11px]">
              <span class="text-base-content/70">{{ t('inspector.audio.fontSize') }}</span>
              <input
                v-model.number="store.storyboard.subtitles.font_size"
                type="number"
                min="24"
                max="140"
                step="2"
                class="input input-xs bg-base-200/70 font-mono"
                @input="scheduleAutoSave()"
              />
            </label>
          </div>

          <div class="grid grid-cols-2 gap-2">
            <label class="flex flex-col gap-1 text-[11px]">
              <span class="text-base-content/70">{{ t('inspector.audio.primaryColor') }}</span>
              <div
                class="flex items-center gap-1.5 rounded-lg border border-base-content/15 bg-base-200/70 px-1.5 py-1"
              >
                <input
                  v-model="store.storyboard.subtitles.primary_color"
                  type="color"
                  class="h-4 w-6 cursor-pointer rounded border-0 bg-transparent p-0"
                  @input="scheduleAutoSave()"
                />
                <span class="font-mono text-[11px]">{{
                  store.storyboard.subtitles.primary_color
                }}</span>
              </div>
            </label>

            <label class="flex flex-col gap-1 text-[11px]">
              <span class="text-base-content/70">{{ t('inspector.audio.highlightColor') }}</span>
              <div
                class="flex items-center gap-1.5 rounded-lg border border-base-content/15 bg-base-200/70 px-1.5 py-1"
              >
                <input
                  v-model="store.storyboard.subtitles.highlight_color"
                  type="color"
                  class="h-4 w-6 cursor-pointer rounded border-0 bg-transparent p-0"
                  @input="scheduleAutoSave()"
                />
                <span class="font-mono text-[11px]">{{
                  store.storyboard.subtitles.highlight_color
                }}</span>
              </div>
            </label>
          </div>

          <label class="flex cursor-pointer items-center justify-between gap-2 pt-1 text-xs">
            <span class="text-base-content/80">{{ t('inspector.audio.burnIn16x9') }}</span>
            <input
              v-model="store.storyboard.subtitles.burn_in_16x9"
              type="checkbox"
              class="toggle toggle-primary toggle-xs"
              @change="scheduleAutoSave()"
            />
          </label>
        </div>
      </div>

      <!-- TAB 3: SHORTS -->
      <div v-else-if="store.inspectorTab === 'shorts' && store.storyboard" class="space-y-3">
        <button
          type="button"
          class="btn btn-xs btn-accent w-full gap-1.5 font-semibold"
          @click="handleAddShort"
        >
          <Plus class="h-3.5 w-3.5" :stroke-width="2" />
          <span>{{ t('inspector.shorts.addAtPlayhead').replace(/^\+\s*/, '') }}</span>
        </button>

        <div
          v-if="shortsList.length === 0"
          class="rounded-xl border border-dashed border-base-content/15 bg-base-100/35 p-4 text-center text-xs text-base-content/60"
        >
          {{ t('inspector.shorts.empty') }}
        </div>

        <div
          v-for="(short, idx) in shortsList"
          :key="`${short.name}-${idx}`"
          class="space-y-2 rounded-xl border p-2.5 transition-colors"
          :class="
            store.selectedShortName === short.name
              ? 'border-accent/55 bg-accent/10'
              : 'border-base-content/10 bg-base-100/40'
          "
          @click="
            store.selectedShortName = short.name;
            store.seekTo(short.start_sec);
          "
        >
          <div class="flex items-center gap-2">
            <input
              type="text"
              class="input input-xs min-w-0 flex-1 bg-base-200/75 font-semibold"
              :value="short.name"
              :aria-label="t('inspector.shorts.name')"
              @click.stop
              @input="
                store.updateShort(idx, { name: ($event.target as HTMLInputElement).value });
                scheduleAutoSave();
              "
            />
            <span class="badge badge-xs badge-soft badge-accent shrink-0 font-mono">
              {{
                t('inspector.shorts.duration', {
                  duration: Math.max(0, short.end_sec - short.start_sec).toFixed(1),
                })
              }}
            </span>
          </div>

          <div class="grid grid-cols-2 gap-2" @click.stop>
            <div class="space-y-1">
              <label class="flex flex-col gap-0.5 text-[11px]">
                <span class="text-base-content/70">{{ t('inspector.shorts.startSec') }}</span>
                <input
                  type="number"
                  min="0"
                  step="0.1"
                  class="input input-xs bg-base-200/75 font-mono"
                  :value="short.start_sec"
                  @input="
                    store.updateShort(idx, {
                      start_sec: Math.max(0, parseNumberOrDefault($event, 0)),
                    });
                    scheduleAutoSave();
                  "
                />
              </label>
              <button
                type="button"
                class="btn btn-xs btn-ghost w-full border border-base-content/10 text-[10px]"
                @click="setShortBoundaryFromPlayhead(idx, 'start_sec')"
              >
                {{ t('inspector.shorts.setStartPlayhead') }}
              </button>
            </div>

            <div class="space-y-1">
              <label class="flex flex-col gap-0.5 text-[11px]">
                <span class="text-base-content/70">{{ t('inspector.shorts.endSec') }}</span>
                <input
                  type="number"
                  min="0"
                  step="0.1"
                  class="input input-xs bg-base-200/75 font-mono"
                  :value="short.end_sec"
                  @input="
                    store.updateShort(idx, {
                      end_sec: Math.max(0, parseNumberOrDefault($event, 0)),
                    });
                    scheduleAutoSave();
                  "
                />
              </label>
              <button
                type="button"
                class="btn btn-xs btn-ghost w-full border border-base-content/10 text-[10px]"
                @click="setShortBoundaryFromPlayhead(idx, 'end_sec')"
              >
                {{ t('inspector.shorts.setEndPlayhead') }}
              </button>
            </div>
          </div>

          <label class="flex flex-col gap-0.5 text-[11px]" @click.stop>
            <span class="text-base-content/70">{{ t('inspector.shorts.subtitleStyle') }}</span>
            <select
              class="select select-xs w-full bg-base-200/80"
              :value="short.subtitle_style ?? ''"
              @change="handleShortStyleChange(idx, $event)"
            >
              <option value="">
                {{
                  t('inspector.shorts.inheritStyle', { style: store.storyboard.subtitles.style })
                }}
              </option>
              <option value="karaoke">{{ t('inspector.audio.styleKaraoke') }}</option>
              <option value="classic">{{ t('inspector.audio.styleClassic') }}</option>
            </select>
          </label>

          <div class="flex items-center justify-between gap-2 pt-1" @click.stop>
            <button
              type="button"
              class="btn btn-xs btn-primary btn-soft flex-1 gap-1"
              :disabled="store.isBusy"
              @click="store.runRenderShorts(short.name)"
            >
              <Play class="h-3 w-3 fill-current" :stroke-width="2" />
              <span>{{ t('inspector.shorts.renderOne') }}</span>
            </button>
            <button
              type="button"
              class="btn btn-xs btn-ghost btn-square text-error hover:bg-error/15"
              :title="t('inspector.shorts.delete')"
              @click="handleRemoveShort(idx)"
            >
              <Trash2 class="h-3.5 w-3.5" :stroke-width="1.75" />
            </button>
          </div>
        </div>
      </div>

      <!-- TAB 4: VALIDATION -->
      <div v-else-if="store.inspectorTab === 'validation' && store.storyboard" class="space-y-3">
        <!-- Status Banner + Re-validate -->
        <div
          class="flex items-center justify-between gap-2 rounded-xl border p-2.5"
          :class="
            !store.validation
              ? 'border-base-content/15 bg-base-100/40'
              : store.validation.valid
                ? 'border-success/35 bg-success/10'
                : 'border-error/40 bg-error/10'
          "
        >
          <div class="flex items-center gap-2 text-xs font-semibold">
            <CheckCircle2
              v-if="store.validation?.valid"
              class="h-4 w-4 shrink-0 text-success"
              :stroke-width="2"
            />
            <AlertCircle
              v-else-if="store.validation"
              class="h-4 w-4 shrink-0 text-error"
              :stroke-width="2"
            />
            <AlertTriangle v-else class="h-4 w-4 shrink-0 text-warning" :stroke-width="2" />
            <span>
              {{
                !store.validation
                  ? t('inspector.validation.notRun')
                  : store.validation.valid
                    ? t('inspector.validation.valid')
                    : t('inspector.validation.invalid')
              }}
            </span>
          </div>

          <button
            type="button"
            class="btn btn-xs btn-outline border-base-content/20 gap-1"
            :disabled="store.isBusy"
            @click="store.runValidate()"
          >
            <RefreshCw class="h-3 w-3" :stroke-width="2" />
            <span>{{ t('inspector.validation.revalidate') }}</span>
          </button>
        </div>

        <!-- Timing Comparison Metrics -->
        <div
          class="grid grid-cols-3 gap-1.5 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5 text-center"
        >
          <div>
            <div class="text-[10px] text-base-content/60">
              {{ t('inspector.validation.voiceoverDuration') }}
            </div>
            <div class="mt-0.5 font-mono text-xs font-semibold text-base-content">
              {{
                store.validation?.voiceover_sec !== null &&
                store.validation?.voiceover_sec !== undefined
                  ? formatTimecode(store.validation.voiceover_sec)
                  : '—'
              }}
            </div>
          </div>

          <div class="border-x border-base-content/10">
            <div class="text-[10px] text-base-content/60">
              {{ t('inspector.validation.segmentsDuration') }}
            </div>
            <div class="mt-0.5 font-mono text-xs font-semibold text-base-content">
              {{ formatTimecode(store.validation?.segments_total_sec ?? store.totalDurationSec) }}
            </div>
          </div>

          <div>
            <div class="text-[10px] text-base-content/60">
              {{ t('inspector.validation.delta') }}
            </div>
            <div
              class="mt-0.5 font-mono text-xs font-semibold"
              :class="isDeltaHealthy ? 'text-success' : 'text-error'"
            >
              {{ deltaFormatted }}
            </div>
          </div>
        </div>

        <!-- auto_fit_last Toggle -->
        <div class="space-y-1 rounded-xl border border-base-content/10 bg-base-100/40 p-2.5">
          <label class="flex cursor-pointer items-center justify-between gap-2 text-xs">
            <span class="font-medium text-base-content/90">
              {{ t('inspector.validation.autoFitLast') }}
            </span>
            <input
              v-model="store.storyboard.auto_fit_last"
              type="checkbox"
              class="toggle toggle-primary toggle-xs"
              @change="scheduleAutoSave()"
            />
          </label>
          <p class="text-[11px] leading-snug text-base-content/55">
            {{ t('inspector.validation.autoFitLastHint') }}
          </p>
        </div>

        <!-- Structured Issues List -->
        <div
          v-if="validationIssues.length === 0 && store.validation?.valid"
          class="flex items-center gap-2 rounded-xl border border-success/25 bg-success/5 p-3 text-xs text-success"
        >
          <CheckCircle2 class="h-4 w-4 shrink-0" :stroke-width="2" />
          <span>{{ t('inspector.validation.noIssues') }}</span>
        </div>

        <div v-else class="space-y-2">
          <div
            v-for="(issue, idx) in validationIssues"
            :key="`${issue.code}-${idx}`"
            class="space-y-1.5 rounded-xl border p-2.5 text-xs"
            :class="
              issue.severity === 'error'
                ? 'border-error/35 bg-error/10'
                : 'border-warning/35 bg-warning/10'
            "
          >
            <div class="flex flex-wrap items-center gap-1.5">
              <span
                class="badge badge-xs font-semibold"
                :class="issue.severity === 'error' ? 'badge-error' : 'badge-warning'"
              >
                {{
                  issue.severity === 'error'
                    ? t('inspector.validation.severityError')
                    : t('inspector.validation.severityWarning')
                }}
              </span>
              <span class="badge badge-xs badge-ghost font-mono text-[10px]">
                {{ issue.code }}
              </span>
              <span
                v-if="issue.field"
                class="badge badge-xs badge-outline font-mono text-[10px] text-base-content/75"
              >
                {{ issue.field }}
              </span>
            </div>
            <p class="leading-snug text-base-content/90">{{ issue.message }}</p>
          </div>
        </div>
      </div>
    </div>

    <!-- Inspector Footer: Manual Save & Status -->
    <div
      class="flex shrink-0 items-center justify-between gap-2 border-t border-base-content/10 bg-base-200/60 px-3 py-2"
    >
      <span class="text-[11px] text-base-content/60">
        {{
          isSaving
            ? t('inspector.saving')
            : store.isDirty
              ? t('toolbar.unsaved')
              : t('inspector.saved')
        }}
      </span>
      <button
        type="button"
        class="btn btn-xs gap-1.5"
        :class="store.isDirty ? 'btn-primary' : 'btn-ghost border border-base-content/15'"
        :disabled="isSaving || !store.hasEpisode"
        @click="saveNow"
      >
        <Save class="h-3.5 w-3.5" :stroke-width="1.75" />
        <span>{{ t('inspector.save') }}</span>
      </button>
    </div>
  </aside>
</template>
