<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import {
  AlertCircle,
  CheckCircle2,
  FolderOpen,
  FolderPlus,
  Info,
  Terminal,
  X,
} from 'lucide-vue-next';
import logoUrl from '@/assets/logo.png';
import { useI18n } from '@/i18n';
import { isTauriRuntime, pickDirectory } from '@/services/api';
import { useStoryforgeStore } from '@/stores/storyforgeStore';
import EpisodeToolbar from '@/components/EpisodeToolbar.vue';
import PreviewStage from '@/components/PreviewStage.vue';
import TranscriptDrawer from '@/components/TranscriptDrawer.vue';
import SegmentInspector from '@/components/SegmentInspector.vue';
import StoryboardTimeline from '@/components/StoryboardTimeline.vue';
import WhisperModal from '@/components/WhisperModal.vue';

const { t } = useI18n();
const store = useStoryforgeStore();

const newEpisodeDialogRef = ref<HTMLDialogElement | null>(null);
const newEpisodeTitle = ref<string>('');
const newEpisodeDir = ref<string>('');
const isTauri = computed<boolean>(() => isTauriRuntime());

const hasNotifications = computed<boolean>(
  () => !isTauri.value || Boolean(store.errorMessage) || Boolean(store.statusMessage),
);

function openNewEpisodeModal(): void {
  newEpisodeTitle.value = '';
  newEpisodeDir.value = '';
  newEpisodeDialogRef.value?.showModal();
}

function closeNewEpisodeModal(): void {
  newEpisodeDialogRef.value?.close();
}

async function handlePickNewEpisodeFolder(): Promise<void> {
  try {
    const picked = await pickDirectory(t('app.selectFolder'));
    if (picked) {
      newEpisodeDir.value = picked;
    }
  } catch (err) {
    store.errorMessage = err instanceof Error ? err.message : String(err);
  }
}

async function handleCreateEpisode(): Promise<void> {
  const title = newEpisodeTitle.value.trim() || undefined;
  const dir = newEpisodeDir.value.trim() || undefined;
  closeNewEpisodeModal();
  await store.initNewEpisode(dir, title);
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || target.isContentEditable;
}

function handleGlobalKeydown(event: KeyboardEvent): void {
  if (event.repeat || event.ctrlKey || event.metaKey || event.altKey) {
    return;
  }
  if (!store.hasEpisode || isEditableElement(event.target)) {
    return;
  }
  if (store.whisperModalOpen || newEpisodeDialogRef.value?.open) {
    return;
  }
  switch (event.code) {
    case 'Space':
      event.preventDefault();
      store.setPlaying(!store.isPlaying);
      break;
    case 'KeyJ':
      event.preventDefault();
      store.shuttleBackward();
      break;
    case 'KeyK':
      event.preventDefault();
      store.shuttleStop();
      break;
    case 'KeyL':
      event.preventDefault();
      store.shuttleForward();
      break;
    case 'ArrowLeft':
      event.preventDefault();
      store.stepToAdjacentCut(-1);
      break;
    case 'ArrowRight':
      event.preventDefault();
      store.stepToAdjacentCut(1);
      break;
    default:
      break;
  }
}

onMounted(() => {
  void store.bootstrap();
  window.addEventListener('keydown', handleGlobalKeydown);
});

onUnmounted(() => {
  window.removeEventListener('keydown', handleGlobalKeydown);
});
</script>

<template>
  <div
    data-theme="leonardo-dark"
    class="studio-bg flex h-screen flex-col overflow-hidden text-base-content"
  >
    <!-- Top Studio Toolbar -->
    <EpisodeToolbar @open-new-episode="openNewEpisodeModal" />

    <!-- Compact Notification Banners -->
    <div
      v-if="hasNotifications"
      class="z-20 flex shrink-0 flex-col gap-1.5 border-b border-base-content/10 bg-base-100/75 px-3 py-1.5 text-xs"
    >
      <div
        v-if="!isTauri"
        class="flex items-center gap-2 rounded-lg border border-info/30 bg-info/10 px-2.5 py-1 text-info"
      >
        <Info class="h-3.5 w-3.5 shrink-0" :stroke-width="2" />
        <span class="truncate">{{ t('app.browserPreviewBanner') }}</span>
      </div>

      <div
        v-if="store.errorMessage"
        role="alert"
        class="flex items-center justify-between gap-2 rounded-lg border border-error/40 bg-error/15 px-2.5 py-1 text-base-content"
      >
        <div class="flex min-w-0 items-center gap-2">
          <AlertCircle class="h-3.5 w-3.5 shrink-0 text-error" :stroke-width="2" />
          <span class="truncate">{{ store.errorMessage }}</span>
        </div>
        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square h-5 min-h-0 w-5 shrink-0"
          :aria-label="t('app.dismiss')"
          @click="store.clearError()"
        >
          <X class="h-3.5 w-3.5" :stroke-width="2" />
        </button>
      </div>

      <div
        v-if="store.statusMessage"
        role="status"
        class="flex items-center justify-between gap-2 rounded-lg border border-success/35 bg-success/10 px-2.5 py-1 text-base-content"
      >
        <div class="flex min-w-0 items-center gap-2">
          <CheckCircle2 class="h-3.5 w-3.5 shrink-0 text-success" :stroke-width="2" />
          <span class="truncate">{{ store.statusMessage }}</span>
        </div>
        <button
          type="button"
          class="btn btn-ghost btn-xs btn-square h-5 min-h-0 w-5 shrink-0"
          :aria-label="t('app.dismiss')"
          @click="store.clearStatus()"
        >
          <X class="h-3.5 w-3.5" :stroke-width="2" />
        </button>
      </div>
    </div>

    <!-- Empty Welcome State -->
    <main
      v-if="!store.hasEpisode"
      class="flex min-h-0 flex-1 items-center justify-center overflow-y-auto p-6"
    >
      <div
        class="glass-panel-strong flex w-full max-w-xl flex-col items-center rounded-2xl border border-base-content/15 p-8 text-center"
      >
        <img
          :src="logoUrl"
          :alt="t('app.name')"
          class="glow-primary mb-5 h-20 w-20 rounded-2xl object-cover shadow-lg shadow-black/50"
        />

        <span class="badge badge-soft badge-primary badge-sm mb-2 font-medium">
          {{ t('app.tagline') }}
        </span>

        <h1 class="text-2xl font-bold tracking-tight text-base-content">
          {{ t('app.emptyTitle') }}
        </h1>

        <p class="mt-2.5 max-w-md text-sm leading-relaxed text-base-content/70">
          {{ t('app.emptySubtitle') }}
        </p>

        <div class="mt-7 flex flex-wrap items-center justify-center gap-3">
          <button
            type="button"
            class="btn btn-md btn-studio-primary gap-2 font-semibold"
            :disabled="store.isBusy"
            @click="openNewEpisodeModal"
          >
            <FolderPlus class="h-4.5 w-4.5" :stroke-width="2" />
            <span>{{ t('app.newEpisode') }}</span>
          </button>

          <button
            type="button"
            class="btn btn-md btn-outline border-base-content/20 gap-2 hover:border-primary/50"
            :disabled="store.isBusy"
            @click="store.openEpisode()"
          >
            <FolderOpen class="h-4.5 w-4.5" :stroke-width="2" />
            <span>{{ t('app.openEpisode') }}</span>
          </button>
        </div>

        <div
          class="mt-7 inline-flex items-center gap-2 rounded-full border border-base-content/12 bg-base-100/60 px-3.5 py-1.5 font-mono text-[11px] text-base-content/75"
        >
          <Terminal class="h-3.5 w-3.5 shrink-0 text-accent" :stroke-width="2" />
          <span>{{ t('app.cliBadge') }}</span>
        </div>
      </div>
    </main>

    <!-- Active Single-Screen Studio Workspace -->
    <template v-else>
      <!-- Upper Split: Preview/Transcript (left/center) + Inspector (right) -->
      <div class="flex min-h-0 flex-1 overflow-hidden">
        <div class="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
          <PreviewStage />
          <TranscriptDrawer v-if="store.transcriptDrawerOpen" />
        </div>

        <SegmentInspector />
      </div>

      <!-- Bottom Storyboard Timeline -->
      <div class="h-[268px] shrink-0">
        <StoryboardTimeline />
      </div>
    </template>

    <!-- New Episode Modal -->
    <dialog id="new-episode-modal" ref="newEpisodeDialogRef" class="modal">
      <div class="modal-box glass-panel-strong max-w-md border border-base-content/15 p-5">
        <div class="flex items-center justify-between gap-2">
          <h3 class="text-base font-semibold text-base-content">{{ t('app.newEpisode') }}</h3>
          <button
            type="button"
            class="btn btn-ghost btn-xs btn-square"
            :aria-label="t('app.close')"
            @click="closeNewEpisodeModal"
          >
            <X class="h-4 w-4" :stroke-width="1.75" />
          </button>
        </div>

        <form class="mt-4 space-y-3" @submit.prevent="handleCreateEpisode">
          <label class="flex flex-col gap-1 text-xs">
            <span class="font-medium text-base-content/80">{{ t('app.episodeTitleLabel') }}</span>
            <input
              v-model="newEpisodeTitle"
              type="text"
              class="input input-sm w-full bg-base-100/65"
              :placeholder="t('app.episodeTitlePlaceholder')"
            />
          </label>

          <label class="flex flex-col gap-1 text-xs">
            <span class="font-medium text-base-content/80">{{ t('app.selectFolder') }}</span>
            <div class="flex gap-1.5">
              <input
                v-model="newEpisodeDir"
                type="text"
                class="input input-sm min-w-0 flex-1 bg-base-100/65 font-mono text-xs"
                :placeholder="t('app.selectFolder')"
              />
              <button
                type="button"
                class="btn btn-sm btn-outline shrink-0 border-base-content/20 gap-1"
                @click="handlePickNewEpisodeFolder"
              >
                <FolderOpen class="h-4 w-4" :stroke-width="1.75" />
              </button>
            </div>
          </label>

          <div class="modal-action mt-5">
            <button type="button" class="btn btn-sm btn-ghost" @click="closeNewEpisodeModal">
              {{ t('app.cancel') }}
            </button>
            <button type="submit" class="btn btn-sm btn-studio-primary font-semibold">
              {{ t('app.create') }}
            </button>
          </div>
        </form>
      </div>

      <form method="dialog" class="modal-backdrop">
        <button type="submit">{{ t('app.close') }}</button>
      </form>
    </dialog>

    <!-- Global Whisper Setup & Model Downloader Modal -->
    <WhisperModal />
  </div>
</template>
