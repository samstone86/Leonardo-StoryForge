import { computed, reactive, ref, type ComputedRef } from 'vue';

export interface LocaleMeta {
  code: string;
  name: string;
  englishName: string;
}

export type LocaleNode = string | { [key: string]: LocaleNode };

export interface LocaleDictionary {
  _meta: LocaleMeta;
  [key: string]: LocaleMeta | LocaleNode;
}

export type TranslationParams = Record<string, string | number>;

export interface I18nInstance {
  locale: ComputedRef<string>;
  availableLocales: ComputedRef<LocaleMeta[]>;
  t: (key: string, params?: TranslationParams) => string;
  setLocale: (code: string) => boolean;
}

const STORAGE_KEY = 'leonardo-storyforge-locale';
const DEFAULT_LOCALE = 'en';

const dictionaries = reactive<Record<string, Record<string, string>>>({});
const localeMetas = reactive<Record<string, LocaleMeta>>({});
const currentLocale = ref<string>(DEFAULT_LOCALE);

const availableLocales = computed<LocaleMeta[]>(() =>
  Object.values(localeMetas).sort((a, b) => a.code.localeCompare(b.code)),
);

const readonlyLocale = computed<string>(() => currentLocale.value);

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function flattenMessages(
  source: Record<string, unknown>,
  prefix = '',
  target: Record<string, string> = {},
): Record<string, string> {
  for (const [key, value] of Object.entries(source)) {
    if (prefix.length === 0 && key === '_meta') {
      continue;
    }
    const fullKey = prefix.length > 0 ? `${prefix}.${key}` : key;
    if (typeof value === 'string') {
      target[fullKey] = value;
    } else if (isPlainRecord(value)) {
      flattenMessages(value, fullKey, target);
    }
  }
  return target;
}

function extractLocaleMeta(value: unknown): LocaleMeta | null {
  if (!isPlainRecord(value) || !isPlainRecord(value._meta)) {
    return null;
  }
  const rawCode = value._meta.code;
  const rawName = value._meta.name;
  const rawEnglishName = value._meta.englishName;

  if (typeof rawCode !== 'string' || typeof rawName !== 'string') {
    return null;
  }

  const code = rawCode.trim().toLowerCase();
  const name = rawName.trim();
  if (code.length === 0 || name.length === 0) {
    return null;
  }

  const englishName =
    typeof rawEnglishName === 'string' && rawEnglishName.trim().length > 0
      ? rawEnglishName.trim()
      : name;

  return { code, name, englishName };
}

function readStoredLocale(): string | null {
  if (typeof window === 'undefined' || typeof window.localStorage === 'undefined') {
    return null;
  }
  try {
    const stored = window.localStorage.getItem(STORAGE_KEY);
    return stored ? stored.trim().toLowerCase() : null;
  } catch (err) {
    console.warn('[i18n] Failed to read stored locale from localStorage:', err);
    return null;
  }
}

function writeStoredLocale(code: string): void {
  if (typeof window === 'undefined' || typeof window.localStorage === 'undefined') {
    return;
  }
  try {
    window.localStorage.setItem(STORAGE_KEY, code);
  } catch (err) {
    console.warn('[i18n] Failed to persist locale to localStorage:', err);
  }
}

function syncDocumentLang(code: string): void {
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.lang = code;
  }
}

function detectSystemLocale(): string {
  if (typeof navigator !== 'undefined' && typeof navigator.language === 'string') {
    if (navigator.language.trim().toLowerCase().startsWith('de')) {
      return 'de';
    }
  }
  return DEFAULT_LOCALE;
}

/**
 * Registers or merges a locale dictionary into the reactive i18n store.
 */
export function registerLocaleDictionary(dict: LocaleDictionary): boolean {
  const meta = extractLocaleMeta(dict);
  if (!meta) {
    return false;
  }

  const flattened = flattenMessages(dict);
  dictionaries[meta.code] = {
    ...(dictionaries[meta.code] ?? {}),
    ...flattened,
  };
  localeMetas[meta.code] = meta;
  return true;
}

const bundledModules = import.meta.glob('../locales/*.json', {
  eager: true,
  import: 'default',
});

for (const [modulePath, moduleValue] of Object.entries(bundledModules)) {
  if (extractLocaleMeta(moduleValue)) {
    registerLocaleDictionary(moduleValue as LocaleDictionary);
  } else {
    console.warn(`[i18n] Skipping invalid bundled locale file: ${modulePath}`);
  }
}

/**
 * Initializes the active locale from `localStorage`, falling back to `navigator.language`
 * (`de*` -> `'de'`, otherwise `'en'`), and synchronizes `<html lang="...">`.
 */
export function initI18n(): void {
  const stored = readStoredLocale();
  let resolved: string;

  if (stored && stored in dictionaries) {
    resolved = stored;
  } else {
    const detected = detectSystemLocale();
    if (detected in dictionaries) {
      resolved = detected;
    } else if (DEFAULT_LOCALE in dictionaries) {
      resolved = DEFAULT_LOCALE;
    } else {
      resolved = Object.keys(dictionaries)[0] ?? DEFAULT_LOCALE;
    }
  }

  currentLocale.value = resolved;
  syncDocumentLang(resolved);
}

/**
 * Switches the active UI locale, persists the selection, and updates `<html lang="...">`.
 */
export function setLocale(code: string): boolean {
  const normalized = code.trim().toLowerCase();
  if (normalized.length === 0 || !(normalized in dictionaries)) {
    return false;
  }

  currentLocale.value = normalized;
  writeStoredLocale(normalized);
  syncDocumentLang(normalized);
  return true;
}

/**
 * Translates a dot-separated key using the fallback chain:
 * `selectedLocale -> 'en' -> 'de' -> key`, interpolating `{param}` placeholders.
 */
export function t(key: string, params?: TranslationParams): string {
  const template =
    dictionaries[currentLocale.value]?.[key] ??
    dictionaries.en?.[key] ??
    dictionaries.de?.[key] ??
    key;

  if (!params) {
    return template;
  }

  return template.replace(/\{([a-zA-Z0-9_]+)\}/g, (match, name: string) => {
    const value = params[name];
    return value !== undefined ? String(value) : match;
  });
}

/**
 * Composable returning reactive locale state and translation helpers for Vue components.
 */
export function useI18n(): I18nInstance {
  return {
    locale: readonlyLocale,
    availableLocales,
    t,
    setLocale,
  };
}

initI18n();
