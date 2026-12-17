(() => {
  'use strict';

  const TOTAL_DURATION_SEC = 18.0;

  const SEGMENTS = [
    {
      id: 'seg-001',
      start: 0.0,
      end: 5.0,
      type: 'clip',
      badge: 'CLIP · 0.5x',
      labelDe: 'Intro: Rom aus der Luft',
      labelEn: 'Intro: Aerial over Rome',
      effectDe: 'Flow-Clip · 0.5x Slow-Mo',
      effectEn: 'Flow Clip · 0.5x Slow-Mo',
      sceneClass: 'scene-rome',
      zoom: 'in',
    },
    {
      id: 'seg-002',
      start: 5.0,
      end: 10.0,
      type: 'image',
      badge: 'IMG · ZOOM IN',
      labelDe: 'Der römische Senat',
      labelEn: 'The Roman Senate',
      effectDe: 'Standbild · Ken Burns In',
      effectEn: 'Still Image · Ken Burns In',
      sceneClass: 'scene-senate',
      zoom: 'in',
    },
    {
      id: 'seg-003',
      start: 10.0,
      end: 14.0,
      type: 'clip',
      badge: 'CLIP · LOOP',
      labelDe: 'Fackelzug am Forum',
      labelEn: 'Torchlight at the Forum',
      effectDe: 'Flow-Clip · Seamless Loop',
      effectEn: 'Flow Clip · Seamless Loop',
      sceneClass: 'scene-forum',
      zoom: 'none',
    },
    {
      id: 'seg-004',
      start: 14.0,
      end: 18.0,
      type: 'image',
      badge: 'IMG · ZOOM OUT',
      labelDe: 'Karte des Westreichs',
      labelEn: 'Map of the Western Empire',
      effectDe: 'Standbild · Ken Burns Out',
      effectEn: 'Still Image · Ken Burns Out',
      sceneClass: 'scene-map',
      zoom: 'out',
    },
  ];

  // Simulated Whisper word-level chunks (with natural chapter pauses around 4.8-5.6, 9.8-10.6, 13.8-14.6)
  const SUBTITLE_CHUNKS = {
    de: [
      { start: 0.3, end: 2.4, words: ['Im', 'Jahr', '476'] },
      { start: 2.4, end: 4.7, words: ['fiel', 'das', 'Westreich.'] },
      { start: 5.6, end: 7.7, words: ['Der', 'Senat', 'schwieg,'] },
      { start: 7.7, end: 9.7, words: ['während', 'neue', 'Mächte'] },
      { start: 10.6, end: 13.7, words: ['Europas', 'Geschichte', 'schrieben.'] },
      { start: 14.6, end: 17.6, words: ['Eine', 'neue', 'Epoche.'] },
    ],
    en: [
      { start: 0.3, end: 2.4, words: ['In', 'the', 'year 476'] },
      { start: 2.4, end: 4.7, words: ['Western', 'Rome', 'fell.'] },
      { start: 5.6, end: 7.7, words: ['The', 'Senate', 'watched'] },
      { start: 7.7, end: 9.7, words: ['as', 'new', 'powers'] },
      { start: 10.6, end: 13.7, words: ['redrew', 'European', 'history.'] },
      { start: 14.6, end: 17.6, words: ['A', 'new', 'era.'] },
    ],
  };

  const I18N = {
    de: {
      'skip.main': 'Zum Hauptinhalt springen',
      'nav.preview': 'Studio-Vorschau',
      'nav.cli': 'CLI & Agenten',
      'nav.features': 'Features',
      'nav.download': 'Download',
      'nav.github': 'GitHub',
      'nav.downloadCta': 'Download',
      'hero.eyebrow': 'Open Source · Desktop & CLI · 100 % Lokal · Strikt LGPL',
      'hero.titleLine1': 'Vom Voiceover zum fertigen',
      'hero.titleAccent': '16:9-Doku-Video & 9:16-Shorts.',
      'hero.subtitle':
        'Leonardo StoryForge vereint eine native Tauri-2-Desktop-App mit Echtzeit-Vorschau und eine maschinenlesbare Headless-CLI über dieselbe <code>storyboard.json</code> — für Google-Flow-Clips, Ken-Burns-Standbilder, Whisper-Karaoke-Untertitel und Auto-Ducking.',
      'hero.ctaDownload': 'Kostenlos herunterladen',
      'hero.ctaPreview': 'Live-Vorschau ansehen',
      'hero.ctaGithub': 'Auf GitHub ansehen',
      'hero.pill1': 'Tauri 2 Studio + <code>storyforge</code> CLI',
      'hero.pill2': 'Natives 9:16 (1080×1920) + Karaoke-ASS',
      'hero.pill3': 'SHA-256 Segment-Cache + NVENC / LGPL',
      'hero.pill4': 'Powered by <code>leonardo-core</code>',
      'preview.kicker': 'Interaktive Studio-Vorschau',
      'preview.title': 'Echtzeit-Vorschau für 16:9-Episoden und 9:16-Shorts — ohne Vorrendern.',
      'preview.desc':
        'Teste den Ablauf direkt im Nachbau der Leonardo-StoryForge-Oberfläche: Wechsle zwischen 16:9 und 9:16, klicke Segmente in der Timeline an und beobachte Ken-Burns, Karaoke-Untertitel und Live-Audio-Ducking synchron zum Voiceover.',
      'replica.episodeTitle': 'Rom 476 n. Chr.',
      'replica.tab16x9': '16:9 Hauptvideo',
      'replica.tab9x16': '9:16 Short (Karaoke)',
      'replica.play': 'Abspielen',
      'replica.pause': 'Pause',
      'replica.voiceover': 'Voiceover',
      'replica.music': 'Musik (Auto-Duck)',
      'replica.inspectorTitle': 'Segment-Inspector',
      'replica.propSegment': 'Aktives Segment',
      'replica.propType': 'Typ & Effekt',
      'replica.propDuration': 'Dauer',
      'replica.propAudio': 'Clip-Ton',
      'replica.propSubtitles': 'Untertitel-Stil',
      'replica.propCache': 'build/ Cache',
      'replica.pausesTitle': 'Whisper Kapitel-Pausen',
      'replica.audioMuted': 'Stumm (Voiceover-Master)',
      'replica.subsKaraoke': 'Karaoke · 3 Wörter',
      'replica.subsSrt': 'Sidecar .srt (16:9)',
      'cli.kicker': 'Headless CLI & KI-Agenten',
      'cli.title': '5 Befehle. Eine <code>storyboard.json</code>. 100 % automatisierbar.',
      'cli.desc':
        'Dieselbe Rust-Engine treibt die Desktop-App und das <code>storyforge</code>-Binary an. KI-Agenten können Episoden vollständig headless anlegen, prüfen und rendern — mit strukturierten JSON-Ausgaben und klaren Exit-Codes (<code>0</code> / <code>2</code>).',
      'cli.copy': 'Kopieren',
      'cli.copied': 'Kopiert!',
      'features.kicker': 'Architektur & Features',
      'features.title': 'Gebaut für schnelle Iterationen und gestochen scharfe Ergebnisse.',
      'features.f1Title': 'Voiceover-Master & Auto-Ducking',
      'features.f1Desc':
        'Das Voiceover bestimmt die exakte Länge. Hintergrundmusik wird mit Crossfades automatisch geloopt und während Sprachpassagen weich abgesenkt — identisch in Web-Audio-Vorschau und FFmpeg-Mix.',
      'features.f2Title': 'Whisper-Analyse & Karaoke-ASS',
      'features.f2Desc':
        'Lokale <code>whisper.cpp</code>-Transkription erkennt Wort-Zeitstempel und Kapitel-Pausen. Erzeugt Sidecar-<code>.srt</code> für 16:9 sowie dynamische <code>karaoke</code>- oder <code>classic</code>-Untertitel für Shorts.',
      'features.f3Title': 'SHA-256 Segment-Cache & Concat',
      'features.f3Desc':
        'Jedes Segment wird einzeln in <code>build/</code> gecacht und verlustfrei per <code>concat</code> zusammengefügt. Änderst du ein Bild oder einen Clip, wird nur dieses eine Segment neu gerendert.',
      'features.f4Title': 'Natives 9:16 Shorts-Rendering',
      'features.f4Desc':
        'Statt das 16:9-Video unscharf hochzuskalieren, rendert StoryForge jeden Short direkt aus den Original-Assets in nativem <code>1080×1920</code> inkl. frischem Ken-Burns und eingebrannten Untertiteln.',
      'features.f5Title': 'Echtzeit-Vorschau im Studio',
      'features.f5Desc':
        'HTML5-<code>&lt;video&gt;</code> mit <code>playbackRate</code> &amp; Loop, deterministischer CSS-Ken-Burns-Zoom, Web Audio API Live-Ducking und Live-Untertitel-Overlay — sofort abspielbar ohne Vorrendern.',
      'features.f6Title': 'Strikt LGPL & leonardo-core',
      'features.f6Desc':
        'Teilt sich den strikt-LGPL-Medienkern (<code>h264_nvenc</code>, <code>h264_mf</code>, <code>h264_videotoolbox</code>, <code>libopenh264</code>) mit <a href="https://samstone86.github.io/Leonardo-PreCut/" target="_blank" rel="noopener noreferrer">Leonardo PreCut</a> — 100 % offline, ohne Abo und Open Source.',
      'download.kicker': 'Download & Open Source',
      'download.title': 'Bereit für deine nächste Episode?',
      'download.desc':
        'Lade die fertigen Desktop-Installer für Windows & macOS oder das eigenständige <code>storyforge</code>-CLI-Binary direkt aus den GitHub Releases herunter.',
      'download.ctaReleases': 'Neuestes Release auf GitHub',
      'download.ctaSource': 'Quellcode & AGENTS.md',
    },
    en: {
      'skip.main': 'Skip to main content',
      'nav.preview': 'Studio Preview',
      'nav.cli': 'CLI & Agents',
      'nav.features': 'Features',
      'nav.download': 'Download',
      'nav.github': 'GitHub',
      'nav.downloadCta': 'Download',
      'hero.eyebrow': 'Open Source · Desktop & CLI · 100% Local · Strictly LGPL',
      'hero.titleLine1': 'From voiceover to finished',
      'hero.titleAccent': '16:9 documentary & 9:16 Shorts.',
      'hero.subtitle':
        'Leonardo StoryForge pairs a native Tauri 2 desktop studio with real-time preview and a machine-readable headless CLI sharing one <code>storyboard.json</code> — built for Google Flow clips, Ken Burns stills, Whisper karaoke subtitles, and auto-ducking.',
      'hero.ctaDownload': 'Download Free',
      'hero.ctaPreview': 'Try Live Preview',
      'hero.ctaGithub': 'View on GitHub',
      'hero.pill1': 'Tauri 2 Studio + <code>storyforge</code> CLI',
      'hero.pill2': 'Native 9:16 (1080×1920) + Karaoke ASS',
      'hero.pill3': 'SHA-256 Segment Cache + NVENC / LGPL',
      'hero.pill4': 'Powered by <code>leonardo-core</code>',
      'preview.kicker': 'Interactive Studio Preview',
      'preview.title': 'Real-time 16:9 & 9:16 preview — zero pre-rendering required.',
      'preview.desc':
        'Explore the Leonardo StoryForge studio workflow live: switch between 16:9 and 9:16, click segments or Whisper chapter pauses, and watch Ken Burns zoom, karaoke captions, and auto-ducking stay locked to the voiceover.',
      'replica.episodeTitle': 'Rome 476 AD',
      'replica.tab16x9': '16:9 Main Video',
      'replica.tab9x16': '9:16 Short (Karaoke)',
      'replica.play': 'Play',
      'replica.pause': 'Pause',
      'replica.voiceover': 'Voiceover',
      'replica.music': 'Music (Auto-Duck)',
      'replica.inspectorTitle': 'Segment Inspector',
      'replica.propSegment': 'Active Segment',
      'replica.propType': 'Type & Effect',
      'replica.propDuration': 'Duration',
      'replica.propAudio': 'Clip Audio',
      'replica.propSubtitles': 'Subtitle Style',
      'replica.propCache': 'build/ Cache',
      'replica.pausesTitle': 'Whisper Chapter Pauses',
      'replica.audioMuted': 'Muted (Voiceover Master)',
      'replica.subsKaraoke': 'Karaoke · 3 Words',
      'replica.subsSrt': 'Sidecar .srt (16:9)',
      'cli.kicker': 'Headless CLI & AI Agents',
      'cli.title': '5 commands. One <code>storyboard.json</code>. 100% automatable.',
      'cli.desc':
        'The exact same Rust core powers both the desktop app and the <code>storyforge</code> binary. AI agents can scaffold, transcribe, validate, and render full episodes headlessly with structured JSON output and exit codes (<code>0</code> / <code>2</code>).',
      'cli.copy': 'Copy',
      'cli.copied': 'Copied!',
      'features.kicker': 'Architecture & Features',
      'features.title': 'Engineered for rapid iteration and razor-sharp output.',
      'features.f1Title': 'Voiceover Master & Auto-Ducking',
      'features.f1Desc':
        'The voiceover sets total episode duration. Background music loops seamlessly with crossfades and ducks smoothly under speech — identically in Web Audio preview and FFmpeg final mix.',
      'features.f2Title': 'Whisper Analysis & Karaoke ASS',
      'features.f2Desc':
        'Local <code>whisper.cpp</code> transcription detects word timestamps and chapter pauses, outputting sidecar <code>.srt</code> for 16:9 and styled <code>karaoke</code> or <code>classic</code> subtitles for Shorts.',
      'features.f3Title': 'SHA-256 Segment Cache & Concat',
      'features.f3Desc':
        'Each segment is hashed and cached in <code>build/</code> before lossless FFmpeg <code>concat</code>. Edit a single clip or still image and only that segment re-renders.',
      'features.f4Title': 'Native 9:16 Shorts Rendering',
      'features.f4Desc':
        'Instead of upscaling cropped 16:9 footage, StoryForge renders each Short straight from original assets at native <code>1080×1920</code> with fresh Ken Burns motion and burned-in captions.',
      'features.f5Title': 'Real-Time Studio Preview',
      'features.f5Desc':
        'HTML5 <code>&lt;video&gt;</code> with <code>playbackRate</code> &amp; loop, deterministic CSS Ken Burns zoom, Web Audio API live ducking, and live caption overlay without pre-rendering.',
      'features.f6Title': 'Strictly LGPL & leonardo-core',
      'features.f6Desc':
        'Shares the strictly-LGPL media engine (<code>h264_nvenc</code>, <code>h264_mf</code>, <code>h264_videotoolbox</code>, <code>libopenh264</code>) with <a href="https://samstone86.github.io/Leonardo-PreCut/" target="_blank" rel="noopener noreferrer">Leonardo PreCut</a> — 100% offline, subscription-free, and Open Source.',
      'download.kicker': 'Download & Open Source',
      'download.title': 'Ready to forge your next episode?',
      'download.desc':
        'Grab native Windows & macOS desktop installers or the standalone <code>storyforge</code> CLI binary straight from GitHub Releases.',
      'download.ctaReleases': 'Latest Release on GitHub',
      'download.ctaSource': 'Source Code & AGENTS.md',
    },
  };

  let currentLang = 'de';
  let currentAspect = '16:9';
  let currentSec = 1.2;
  let userPaused = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  let offscreenPaused = false;
  let rafId = 0;
  let lastFrameTs = 0;
  let lastActiveSegIdx = -1;

  // DOM refs
  const studioReplica = document.getElementById('studio-replica');
  const stageFrame = document.getElementById('stage-frame');
  const stageVisual = document.getElementById('stage-visual');
  const shortsSafeZone = document.getElementById('shorts-safe-zone');
  const stageSegBadge = document.getElementById('stage-seg-badge');
  const stageResBadge = document.getElementById('stage-res-badge');
  const stageSubtitle = document.getElementById('stage-subtitle');
  const demoTimecode = document.getElementById('demo-timecode');
  const meterVoice = document.getElementById('meter-voice');
  const meterVoiceDb = document.getElementById('meter-voice-db');
  const meterMusic = document.getElementById('meter-music');
  const meterMusicDb = document.getElementById('meter-music-db');
  const inspLabel = document.getElementById('insp-label');
  const inspEffect = document.getElementById('insp-effect');
  const inspDuration = document.getElementById('insp-duration');
  const inspAudio = document.getElementById('insp-audio');
  const inspSubs = document.getElementById('insp-subs');
  const playToggleBtn = document.getElementById('demo-play-toggle');
  const timelineTrack = document.getElementById('timeline-track');
  const timelinePlayhead = document.getElementById('timeline-playhead');
  const timelineSegButtons = Array.from(document.querySelectorAll('.tl-segment'));

  function tr(key) {
    return (I18N[currentLang] && I18N[currentLang][key]) || I18N.de[key] || key;
  }

  function formatTimecode(sec) {
    const clamped = Math.max(0, sec);
    const mins = Math.floor(clamped / 60);
    const secs = Math.floor(clamped % 60);
    const tenths = Math.floor((clamped - Math.floor(clamped)) * 10);
    return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}.${tenths}`;
  }

  function applyLanguage(lang) {
    currentLang = lang === 'en' ? 'en' : 'de';
    document.documentElement.lang = currentLang;

    document.querySelectorAll('[data-i18n]').forEach((el) => {
      const key = el.getAttribute('data-i18n');
      if (!key) return;
      const val = tr(key);
      if (val.includes('<')) {
        el.innerHTML = val;
      } else {
        el.textContent = val;
      }
    });

    document.querySelectorAll('.lang-btn').forEach((btn) => {
      const isMatch = btn.getAttribute('data-lang') === currentLang;
      btn.classList.toggle('is-active', isMatch);
      btn.setAttribute('aria-pressed', String(isMatch));
    });

    updatePlayToggleLabel();
    lastActiveSegIdx = -1;
    renderStudioState();
  }

  function updatePlayToggleLabel() {
    if (!playToggleBtn) return;
    playToggleBtn.textContent = userPaused ? tr('replica.play') : tr('replica.pause');
  }

  function setAspect(aspect) {
    currentAspect = aspect === '9:16' ? '9:16' : '16:9';
    if (stageFrame) {
      stageFrame.classList.toggle('is-16x9', currentAspect === '16:9');
      stageFrame.classList.toggle('is-9x16', currentAspect === '9:16');
    }
    if (shortsSafeZone) {
      shortsSafeZone.hidden = currentAspect !== '9:16';
    }
    if (stageResBadge) {
      stageResBadge.textContent =
        currentAspect === '9:16' ? '1080×1920 · 30 fps' : '1920×1080 · 30 fps';
    }
    if (inspSubs) {
      inspSubs.textContent =
        currentAspect === '9:16' ? tr('replica.subsKaraoke') : tr('replica.subsSrt');
    }

    document.querySelectorAll('#preview-aspect-tabs [role="tab"]').forEach((tab) => {
      const active = tab.getAttribute('data-aspect') === currentAspect;
      tab.setAttribute('aria-selected', String(active));
      tab.tabIndex = active ? 0 : -1;
    });

    renderStudioState();
  }

  function findSegmentIndex(sec) {
    for (let i = 0; i < SEGMENTS.length; i += 1) {
      if (sec >= SEGMENTS[i].start && sec < SEGMENTS[i].end) {
        return i;
      }
    }
    return SEGMENTS.length - 1;
  }

  function renderStudioState() {
    const segIdx = findSegmentIndex(currentSec);
    const seg = SEGMENTS[segIdx];
    const progress = Math.max(0, Math.min(1, (currentSec - seg.start) / (seg.end - seg.start)));

    if (demoTimecode) {
      demoTimecode.textContent = formatTimecode(currentSec);
    }

    // Compositor-only Ken Burns / slow motion transform
    if (stageVisual) {
      let scale = 1.0;
      if (seg.zoom === 'in') {
        scale = 1.0 + 0.12 * progress;
      } else if (seg.zoom === 'out') {
        scale = 1.12 - 0.12 * progress;
      } else {
        scale = 1.03 + 0.02 * Math.sin(progress * Math.PI);
      }
      stageVisual.style.transform = `scale(${scale.toFixed(4)})`;
    }

    if (segIdx !== lastActiveSegIdx) {
      lastActiveSegIdx = segIdx;
      if (stageVisual) {
        stageVisual.className = `stage-visual ${seg.sceneClass}`;
      }
      if (stageSegBadge) {
        stageSegBadge.textContent = seg.badge;
        stageSegBadge.className = `stage-badge ${seg.type === 'clip' ? 'badge-clip' : 'badge-img'}`;
      }
      if (inspLabel) {
        inspLabel.textContent = currentLang === 'en' ? seg.labelEn : seg.labelDe;
      }
      if (inspEffect) {
        inspEffect.textContent = currentLang === 'en' ? seg.effectEn : seg.effectDe;
      }
      if (inspDuration) {
        inspDuration.textContent = `${(seg.end - seg.start).toFixed(1)} s`;
      }
      if (inspAudio) {
        inspAudio.textContent = tr('replica.audioMuted');
      }
      if (inspSubs) {
        inspSubs.textContent =
          currentAspect === '9:16' ? tr('replica.subsKaraoke') : tr('replica.subsSrt');
      }
      timelineSegButtons.forEach((btn, idx) => {
        btn.classList.toggle('is-active', idx === segIdx);
      });
    }

    // Playhead translation across timeline width
    if (timelinePlayhead && timelineTrack) {
      const ratio = currentSec / TOTAL_DURATION_SEC;
      const trackWidth = timelineTrack.clientWidth;
      timelinePlayhead.style.transform = `translateX(${(ratio * trackWidth).toFixed(1)}px)`;
    }

    // Live Subtitle Chunk + Active Karaoke Word + Speech-driven Ducking
    const chunks = SUBTITLE_CHUNKS[currentLang] || SUBTITLE_CHUNKS.de;
    const activeChunk = chunks.find((c) => currentSec >= c.start && currentSec < c.end);

    if (stageSubtitle) {
      if (activeChunk) {
        const chunkProgress =
          (currentSec - activeChunk.start) / (activeChunk.end - activeChunk.start);
        const activeWordIdx = Math.min(
          activeChunk.words.length - 1,
          Math.floor(chunkProgress * activeChunk.words.length),
        );
        const html = activeChunk.words
          .map((w, idx) => {
            const cls =
              currentAspect === '9:16' && idx === activeWordIdx ? 'sub-word is-active' : 'sub-word';
            return `<span class="${cls}">${w}</span>`;
          })
          .join(' ');
        if (stageSubtitle.dataset.rendered !== html) {
          stageSubtitle.innerHTML = html;
          stageSubtitle.dataset.rendered = html;
        }
      } else if (stageSubtitle.dataset.rendered !== '') {
        stageSubtitle.innerHTML = '';
        stageSubtitle.dataset.rendered = '';
      }
    }

    // Live Audio Ducking meters
    const isSpeaking = Boolean(activeChunk);
    const voiceLevel = isSpeaking ? 0.62 + 0.25 * Math.abs(Math.sin(currentSec * 7.5)) : 0.08;
    const musicLevel = isSpeaking ? 0.26 : 0.72;
    if (meterVoice) meterVoice.style.transform = `scaleX(${voiceLevel.toFixed(3)})`;
    if (meterMusic) meterMusic.style.transform = `scaleX(${musicLevel.toFixed(3)})`;
    if (meterVoiceDb) meterVoiceDb.textContent = isSpeaking ? '-2 dB' : '-48 dB';
    if (meterMusicDb) meterMusicDb.textContent = isSpeaking ? '-26 dB' : '-14 dB';
  }

  function tick(ts) {
    if (userPaused || offscreenPaused || document.hidden) {
      rafId = 0;
      lastFrameTs = 0;
      return;
    }

    if (lastFrameTs === 0) {
      lastFrameTs = ts;
    }
    const dt = Math.min(0.1, (ts - lastFrameTs) / 1000);
    lastFrameTs = ts;

    currentSec = (currentSec + dt) % TOTAL_DURATION_SEC;
    renderStudioState();
    rafId = window.requestAnimationFrame(tick);
  }

  function syncAnimationLoop() {
    const shouldRun = !userPaused && !offscreenPaused && !document.hidden;
    if (shouldRun && rafId === 0) {
      lastFrameTs = 0;
      rafId = window.requestAnimationFrame(tick);
    } else if (!shouldRun && rafId !== 0) {
      window.cancelAnimationFrame(rafId);
      rafId = 0;
      lastFrameTs = 0;
    }
  }

  // Accessible tablist wiring (roving tabindex + Arrow/Home/End + hidden="until-found" beforematch)
  function wireTablist(tablistEl, onSelect) {
    if (!tablistEl) return;
    const tabs = Array.from(tablistEl.querySelectorAll('[role="tab"]'));

    tabs.forEach((tab, index) => {
      tab.addEventListener('click', () => onSelect(tab));
      tab.addEventListener('keydown', (event) => {
        let nextIndex = -1;
        if (event.key === 'ArrowRight') nextIndex = (index + 1) % tabs.length;
        else if (event.key === 'ArrowLeft') nextIndex = (index - 1 + tabs.length) % tabs.length;
        else if (event.key === 'Home') nextIndex = 0;
        else if (event.key === 'End') nextIndex = tabs.length - 1;

        if (nextIndex !== -1) {
          event.preventDefault();
          const targetTab = tabs[nextIndex];
          targetTab.focus();
          onSelect(targetTab);
        }
      });
    });
  }

  function selectCliTab(selectedTab) {
    const key = selectedTab.getAttribute('data-cli');
    if (!key) return;

    document.querySelectorAll('#cli-tabs [role="tab"]').forEach((tab) => {
      const isSelected = tab === selectedTab;
      tab.setAttribute('aria-selected', String(isSelected));
      tab.tabIndex = isSelected ? 0 : -1;
    });

    document.querySelectorAll('.cli-panel').forEach((panel) => {
      const isMatch = panel.id === `cli-panel-${key}`;
      if (isMatch) {
        panel.removeAttribute('hidden');
      } else {
        panel.setAttribute('hidden', 'until-found');
      }
    });
  }

  function initEventListeners() {
    // Language switcher
    document.querySelectorAll('.lang-btn').forEach((btn) => {
      btn.addEventListener('click', () => {
        applyLanguage(btn.getAttribute('data-lang') || 'de');
      });
    });

    // Play / Pause control (WCAG 2.2.2)
    if (playToggleBtn) {
      playToggleBtn.addEventListener('click', () => {
        userPaused = !userPaused;
        updatePlayToggleLabel();
        syncAnimationLoop();
      });
    }

    // 16:9 / 9:16 aspect tabs
    wireTablist(document.getElementById('preview-aspect-tabs'), (tab) => {
      setAspect(tab.getAttribute('data-aspect') || '16:9');
    });

    // Timeline segment click -> seek playhead without scrolling page
    timelineSegButtons.forEach((btn) => {
      btn.addEventListener('click', () => {
        const idx = Number(btn.getAttribute('data-seg-index'));
        if (Number.isInteger(idx) && SEGMENTS[idx]) {
          currentSec = SEGMENTS[idx].start + 0.1;
          renderStudioState();
        }
      });
    });

    // Chapter pause chips & Short bracket quick-seek
    document.querySelectorAll('[data-seek]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const targetSec = Number(btn.getAttribute('data-seek'));
        if (Number.isFinite(targetSec)) {
          currentSec = targetSec;
          if (btn.id === 'short-bracket-btn') {
            setAspect('9:16');
          }
          renderStudioState();
        }
      });
    });

    // CLI workflow tabs + beforematch find-in-page sync
    wireTablist(document.getElementById('cli-tabs'), selectCliTab);
    document.querySelectorAll('.cli-panel').forEach((panel) => {
      panel.addEventListener('beforematch', () => {
        const key = panel.id.replace('cli-panel-', '');
        const matchingTab = document.getElementById(`cli-tab-${key}`);
        if (matchingTab) selectCliTab(matchingTab);
      });
    });

    // Copy buttons
    document.querySelectorAll('.copy-btn').forEach((btn) => {
      btn.addEventListener('click', async () => {
        const text = btn.getAttribute('data-copy');
        if (!text || !navigator.clipboard) return;
        try {
          await navigator.clipboard.writeText(text);
          btn.textContent = tr('cli.copied');
          window.setTimeout(() => {
            btn.textContent = tr('cli.copy');
          }, 1600);
        } catch {
          // Clipboard permission unavailable; leave button label unchanged.
        }
      });
    });

    // Efficient background processing (Modern Web Guidance):
    // Pause animation when preview is off-screen or tab is hidden.
    document.addEventListener('visibilitychange', syncAnimationLoop);

    if (studioReplica) {
      const supportsContentVisibility = 'contentVisibility' in document.documentElement.style;
      if (supportsContentVisibility) {
        studioReplica.addEventListener('contentvisibilityautostatechange', (event) => {
          offscreenPaused = Boolean(event.skipped);
          syncAnimationLoop();
        });
      }
      if ('IntersectionObserver' in window) {
        const observer = new IntersectionObserver(
          (entries) => {
            for (const entry of entries) {
              offscreenPaused = !entry.isIntersecting;
              syncAnimationLoop();
            }
          },
          { rootMargin: '120px' },
        );
        observer.observe(studioReplica);
      }
    }
  }

  async function fetchLatestReleaseTag() {
    const versionPill = document.getElementById('hero-version-pill');
    const releaseMeta = document.getElementById('release-meta');
    try {
      const resp = await fetch(
        'https://api.github.com/repos/samstone86/Leonardo-StoryForge/releases/latest',
        { headers: { Accept: 'application/vnd.github+json' } },
      );
      if (!resp.ok) return;
      const data = await resp.json();
      if (data && typeof data.tag_name === 'string' && data.tag_name.length > 0) {
        if (versionPill) versionPill.textContent = data.tag_name;
        if (releaseMeta) {
          releaseMeta.textContent = `Latest Release: ${data.tag_name} · github.com/samstone86/Leonardo-StoryForge`;
        }
      }
    } catch {
      // Offline or unauthenticated rate limit: keep static fallback.
    }
  }

  initEventListeners();
  applyLanguage('de');
  setAspect('16:9');
  syncAnimationLoop();
  fetchLatestReleaseTag();
})();
