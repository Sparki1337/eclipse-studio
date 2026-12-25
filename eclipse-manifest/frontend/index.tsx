import { useCallback, useEffect, useState, type CSSProperties } from 'react';
import { callable, definePlugin } from '@steambrew/client';

type CardMode = 'full' | 'button' | 'crocodile' | 'eclipse';
type ManifestService = 'ryuu' | 'hubcap';
type ThemeId =
  | 'oled'
  | 'graphite'
  | 'steel'
  | 'light'
  | 'ruby'
  | 'amber'
  | 'gold'
  | 'forest'
  | 'cyan'
  | 'midnight'
  | 'cosmos'
  | 'rose'
  | 'wine'
  | 'coffee';

type AccentId =
  | 'white'
  | 'red'
  | 'orange'
  | 'amber'
  | 'gold'
  | 'lime'
  | 'mint'
  | 'cyan'
  | 'blue'
  | 'violet'
  | 'pink'
  | 'rose';

type ThemeOption = {
  id: ThemeId;
  name: string;
  bg: string;
  panel: string;
  border: string;
  text: string;
  muted: string;
  light?: boolean;
};

type AccentOption = {
  id: AccentId;
  name: string;
  dark: string;
  light: string;
};

// Все 14 тем оформления, совпадающие с Eclipse Studio
const THEMES: ThemeOption[] = [
  { id: 'oled',     name: 'Чёрная',     bg: '#000000', panel: '#08080a', border: 'rgba(255,255,255,.11)', text: '#f8fafc', muted: '#8f98a6' },
  { id: 'graphite', name: 'Графит',     bg: '#090a0d', panel: '#131418', border: 'rgba(255,255,255,.09)', text: '#f1f5f9', muted: '#94a3b8' },
  { id: 'steel',    name: 'Серая',      bg: '#11141a', panel: '#1c212b', border: 'rgba(255,255,255,.12)', text: '#f1f5f9', muted: '#9aa6b8' },
  { id: 'light',    name: 'Белая',      bg: '#edf1f7', panel: '#ffffff', border: 'rgba(15,23,42,.12)',   text: '#0f172a', muted: '#475569', light: true },
  { id: 'ruby',     name: 'Красная',    bg: '#0e0508', panel: '#1a0a10', border: 'rgba(255,140,170,.14)', text: '#fff1f2', muted: '#b38b96' },
  { id: 'amber',    name: 'Оранжевая',  bg: '#0e0804', panel: '#1a1008', border: 'rgba(255,190,140,.14)', text: '#fff7ed', muted: '#b39986' },
  { id: 'gold',     name: 'Жёлтая',     bg: '#0c0a04', panel: '#181408', border: 'rgba(255,225,140,.14)', text: '#fefce8', muted: '#ada382' },
  { id: 'forest',   name: 'Зелёная',    bg: '#050c09', panel: '#0c1813', border: 'rgba(160,255,210,.13)', text: '#f0fdf4', muted: '#85a897' },
  { id: 'cyan',     name: 'Бирюзовая',  bg: '#040c10', panel: '#0a1c24', border: 'rgba(140,240,255,.14)', text: '#ecfeff', muted: '#7ea6b0' },
  { id: 'midnight', name: 'Синяя',      bg: '#060a16', panel: '#0f1629', border: 'rgba(150,180,255,.14)', text: '#eff6ff', muted: '#8c9ec4' },
  { id: 'cosmos',   name: 'Фиолетовая', bg: '#09061a', panel: '#150e2b', border: 'rgba(190,160,255,.14)', text: '#faf5ff', muted: '#9d8eb8' },
  { id: 'rose',     name: 'Розовая',    bg: '#0e050c', panel: '#1a0a18', border: 'rgba(255,150,235,.14)', text: '#fdf2f8', muted: '#b08aa6' },
  { id: 'wine',     name: 'Винная',     bg: '#0c0407', panel: '#1c0910', border: 'rgba(255,120,150,.16)', text: '#fff1f4', muted: '#ad8490' },
  { id: 'coffee',   name: 'Кофе',       bg: '#0b0805', panel: '#19130c', border: 'rgba(235,200,145,.15)', text: '#fdf6ea', muted: '#a89780' },
];

// Все 12 акцентных цветов с отдельным затемнённым вариантом для светлой темы
const ACCENTS: AccentOption[] = [
  { id: 'white',  name: 'Белый',      dark: '#ffffff', light: '#1e293b' },
  { id: 'red',    name: 'Красный',    dark: '#ff5252', light: '#dc2626' },
  { id: 'orange', name: 'Оранжевый',  dark: '#ff8c42', light: '#c2410c' },
  { id: 'amber',  name: 'Жёлтый',     dark: '#ffc83b', light: '#b45309' },
  { id: 'gold',   name: 'Золотой',    dark: '#e5c158', light: '#a16207' },
  { id: 'lime',   name: 'Лаймовый',   dark: '#b4f043', light: '#4d7c0f' },
  { id: 'mint',   name: 'Мятный',     dark: '#52ebb5', light: '#047857' },
  { id: 'cyan',   name: 'Бирюзовый',  dark: '#38d9f5', light: '#0e7490' },
  { id: 'blue',   name: 'Синий',      dark: '#4d9fff', light: '#2563eb' },
  { id: 'violet', name: 'Фиолетовый', dark: '#a77bfe', light: '#7c3aed' },
  { id: 'pink',   name: 'Розовый',    dark: '#f768b7', light: '#db2777' },
  { id: 'rose',   name: 'Малиновый',  dark: '#ff6987', light: '#e11d48' },
];

function hexToRgb(hex: string): string {
  const n = parseInt(hex.slice(1), 16);
  return `${(n >> 16) & 255}, ${(n >> 8) & 255}, ${n & 255}`;
}

type InstalledGame = {
  appid: string;
  name: string;
  installedAt: number;
  luaCount?: number;
  manifestCount?: number;
  missingLua?: boolean;
};

type PluginStateReply = {
  success: boolean;
  message: string;
  cardMode?: CardMode;
  theme?: string;
  accent?: string;
  storageOk?: boolean;
  service?: ManifestService;
  hasRyuuKey?: boolean;
  hasHubcapKey?: boolean;
  validationError?: string;
  installedGames?: InstalledGame[];
  removedCount?: number;
};

const getPluginState = callable<[], string>('get_plugin_state');
const setCardModeRequest = callable<[{ mode: CardMode }], string>('set_card_mode');
const setThemeRequest = callable<[{ theme: string }], string>('set_theme');
const setAccentRequest = callable<[{ accent: string }], string>('set_accent');
const setServiceSettings = callable<[{ payload: string }], string>('set_service_settings');
const removeManifest = callable<[{ appid: string }], string>('remove_manifest');

const KEY_PAGES: Record<ManifestService, string> = {
  ryuu: 'https://generator.ryuu.lol/api',
  hubcap: 'https://hubcapmanifest.com/api-keys/',
};
const DISCORD_PAGES: Record<ManifestService, string> = {
  ryuu: 'https://discord.gg/manifests',
  hubcap: 'https://discord.gg/hubcapsmanifest',
};

const PAGE_SIZE = 5;

function openExternalPage(url: string): void {
  try {
    SteamClient.System.OpenInSystemBrowser(url);
  } catch {
    window.open(url, '_blank', 'noopener,noreferrer');
  }
}

function EclipseLogo({ color, size = 20 }: { color: string; size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <circle cx="12" cy="12" r="9" fill={color} />
      <circle cx="15.5" cy="9.5" r="7.2" fill="#0b0d12" opacity="0.88" />
    </svg>
  );
}

function ModePreview({ mode, color, muted }: { mode: CardMode; color: string; muted: string }) {
  if (mode === 'full') {
    return (
      <svg width="34" height="22" viewBox="0 0 34 22" fill="none" aria-hidden="true">
        <rect x="1" y="1" width="32" height="20" rx="4" stroke={color} strokeWidth="1.4" opacity="0.9" />
        <rect x="5" y="5" width="14" height="3" rx="1.5" fill={color} />
        <rect x="5" y="10" width="22" height="2" rx="1" fill={muted} opacity="0.65" />
        <rect x="5" y="14" width="11" height="4" rx="1.5" fill={color} opacity="0.45" />
      </svg>
    );
  }
  if (mode === 'button') {
    return (
      <svg width="34" height="22" viewBox="0 0 34 22" fill="none" aria-hidden="true">
        <rect x="3" y="7" width="28" height="8" rx="4" stroke={color} strokeWidth="1.4" fill={color} fillOpacity="0.18" />
        <rect x="9" y="10" width="16" height="2" rx="1" fill={color} />
      </svg>
    );
  }
  return (
    <svg width="34" height="22" viewBox="0 0 34 22" fill="none" aria-hidden="true">
      <circle cx="17" cy="11" r="8" stroke={color} strokeWidth="1.4" fill={color} fillOpacity="0.14" />
      <circle cx="17" cy="11" r="4" fill={color} />
      <circle cx="19" cy="9.5" r="3" fill="#090a0d" opacity="0.85" />
    </svg>
  );
}

const THEME_CACHE_KEY = 'eclipse-manifest-theme';
const ACCENT_CACHE_KEY = 'eclipse-manifest-accent';
const MODE_CACHE_KEY = 'eclipse-manifest-card-mode';

function readCachedTheme(): ThemeId {
  try {
    const val = window.localStorage?.getItem(THEME_CACHE_KEY);
    if (val && THEMES.some((t) => t.id === val)) return val as ThemeId;
  } catch { /* ошибка доступа к localStorage не критична */ }
  return 'graphite';
}
function readCachedAccent(): AccentId {
  try {
    const val = window.localStorage?.getItem(ACCENT_CACHE_KEY);
    if (val && ACCENTS.some((a) => a.id === val)) return val as AccentId;
  } catch { /* ошибка доступа к localStorage не критична */ }
  return 'mint';
}
function readCachedCardMode(): CardMode {
  try {
    const val = window.localStorage?.getItem(MODE_CACHE_KEY);
    if (val === 'full' || val === 'button' || val === 'eclipse') return val;
  } catch { /* ошибка доступа к localStorage не критична */ }
  return 'full';
}
function writeCache(key: string, value: string): void {
  try { window.localStorage?.setItem(key, value); } catch { /* ошибка доступа к localStorage не критична */ }
}

function PluginContent() {
  const [query, setQuery] = useState('');
  const [page, setPage] = useState(0);
  const [cardMode, setCardModeState] = useState<CardMode>(() => readCachedCardMode());
  const [savingMode, setSavingMode] = useState(false);
  const [currentTheme, setCurrentTheme] = useState<ThemeId>(() => readCachedTheme());
  const [currentAccent, setCurrentAccent] = useState<AccentId>(() => readCachedAccent());
  const [storageOk, setStorageOk] = useState(true);
  const [service, setService] = useState<ManifestService>('ryuu');
  const [ryuuKey, setRyuuKey] = useState('');
  const [hubcapKey, setHubcapKey] = useState('');
  const [hasRyuuKey, setHasRyuuKey] = useState(false);
  const [hasHubcapKey, setHasHubcapKey] = useState(false);
  const [savingService, setSavingService] = useState(false);
  const [installedGames, setInstalledGames] = useState<InstalledGame[]>([]);
  const [loading, setLoading] = useState(true);
  const [message, setMessage] = useState('');
  const [messageError, setMessageError] = useState(false);
  const [confirmingAppId, setConfirmingAppId] = useState('');
  const [busyAppId, setBusyAppId] = useState('');

  const theme = THEMES.find((t) => t.id === currentTheme) || THEMES[1];
  const accentObj = ACCENTS.find((a) => a.id === currentAccent) || ACCENTS[6];
  const accent = theme.light ? accentObj.light : accentObj.dark;
  const accentRgb = hexToRgb(accent);
  const softBg = theme.light ? 'rgba(15,23,42,.04)' : 'rgba(255,255,255,.03)';
  const subtleBorder = theme.light ? 'rgba(15,23,42,.1)' : 'rgba(255,255,255,.075)';
  const danger = theme.light ? '#dc2626' : '#ff7b8f';
  const success = theme.light ? '#059669' : '#59e8b3';

  const notify = (text: string, isError = false) => {
    setMessage(text);
    setMessageError(isError);
  };

  const loadState = useCallback(async () => {
    setLoading(true);
    try {
      const reply = JSON.parse(await getPluginState()) as PluginStateReply;
      if (!reply.success) throw new Error(reply.message);
      const nextMode = reply.cardMode || 'full';
      setCardModeState(nextMode);
      writeCache(MODE_CACHE_KEY, nextMode);
      if (reply.theme && THEMES.some((t) => t.id === reply.theme)) {
        setCurrentTheme(reply.theme as ThemeId);
        writeCache(THEME_CACHE_KEY, reply.theme);
      }
      if (reply.accent && ACCENTS.some((a) => a.id === reply.accent)) {
        setCurrentAccent(reply.accent as AccentId);
        writeCache(ACCENT_CACHE_KEY, reply.accent);
      }
      setStorageOk(reply.storageOk !== false);
      setService(reply.service || 'ryuu');
      setHasRyuuKey(reply.hasRyuuKey === true);
      setHasHubcapKey(reply.hasHubcapKey === true);
      setInstalledGames(Array.isArray(reply.installedGames) ? reply.installedGames : []);
      setMessage('');
      setMessageError(false);
    } catch (error) {
      notify(`Не удалось загрузить настройки: ${String(error)}`, true);
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadState();
  }, [loadState]);

  const changeTheme = async (themeId: ThemeId) => {
    if (themeId === currentTheme) return;
    const previous = currentTheme;
    setCurrentTheme(themeId);
    writeCache(THEME_CACHE_KEY, themeId);
    try {
      const reply = JSON.parse(await setThemeRequest({ theme: themeId })) as PluginStateReply;
      if (!reply.success) throw new Error(reply.message);
      notify(`Тема «${THEMES.find((t) => t.id === themeId)?.name || themeId}» сохранена`);
    } catch (error) {
      setCurrentTheme(previous);
      notify(`Не удалось сохранить тему: ${String(error)}`, true);
    }
  };

  const changeAccent = async (accentId: AccentId) => {
    if (accentId === currentAccent) return;
    const previous = currentAccent;
    setCurrentAccent(accentId);
    writeCache(ACCENT_CACHE_KEY, accentId);
    try {
      const reply = JSON.parse(await setAccentRequest({ accent: accentId })) as PluginStateReply;
      if (!reply.success) throw new Error(reply.message);
      notify(`Акцент «${ACCENTS.find((a) => a.id === accentId)?.name || accentId}» сохранён`);
    } catch (error) {
      setCurrentAccent(previous);
      notify(`Не удалось сохранить акцент: ${String(error)}`, true);
    }
  };

  const changeCardMode = async (mode: CardMode) => {
    if (savingMode || mode === cardMode) return;
    setSavingMode(true);
    const previous = cardMode;
    setCardModeState(mode);
    writeCache(MODE_CACHE_KEY, mode);
    try {
      const reply = JSON.parse(await setCardModeRequest({ mode })) as PluginStateReply;
      if (!reply.success) throw new Error(reply.message);
      notify('Режим карточки сохранён');
    } catch (error) {
      setCardModeState(previous);
      notify(`Не удалось сохранить режим: ${String(error)}`, true);
    } finally {
      setSavingMode(false);
    }
  };

  const saveManifestService = async () => {
    setSavingService(true);
    try {
      const payload = JSON.stringify({
        service,
        ryuuKey: ryuuKey.trim(),
        hubcapKey: hubcapKey.trim(),
        clearRyuu: false,
        clearHubcap: false,
      });
      const reply = JSON.parse(await setServiceSettings({ payload })) as PluginStateReply;
      if (!reply.success) throw new Error(reply.message);
      setHasRyuuKey(reply.hasRyuuKey === true);
      setHasHubcapKey(reply.hasHubcapKey === true);
      setRyuuKey('');
      setHubcapKey('');
      if (reply.validationError) {
        notify(`Сохранено, но ключ не прошёл проверку: ${reply.validationError}`, true);
      } else {
        notify('Сервис и API-ключ сохранены');
      }
    } catch (error) {
      notify(`Не удалось сохранить сервис: ${String(error)}`, true);
    } finally {
      setSavingService(false);
    }
  };

  const removeGame = async (appid: string) => {
    if (confirmingAppId !== appid) {
      setConfirmingAppId(appid);
      return;
    }
    setBusyAppId(appid);
    try {
      const reply = JSON.parse(await removeManifest({ appid })) as PluginStateReply;
      if (!reply.success) throw new Error(reply.message);
      setConfirmingAppId('');
      await loadState();
      notify(reply.message);
    } catch (error) {
      notify(`Не удалось удалить файлы: ${String(error)}`, true);
    } finally {
      setBusyAppId('');
    }
  };

  const term = query.trim().toLowerCase();
  const matches = installedGames.filter(
    (game) =>
      !term ||
      String(game.appid).includes(term) ||
      (game.name || '').toLowerCase().includes(term),
  );
  const pages = Math.max(1, Math.ceil(matches.length / PAGE_SIZE));
  const current = Math.min(page, pages - 1);
  const start = current * PAGE_SIZE;
  const visibleGames = matches.slice(start, start + PAGE_SIZE);

  useEffect(() => {
    if (page !== current) setPage(current);
  }, [page, current]);

  const cardStyle: CSSProperties = {
    overflow: 'hidden',
    border: `1px solid ${theme.border}`,
    borderRadius: 12,
    background: theme.panel,
    boxShadow: theme.light ? '0 4px 14px rgba(15,23,42,.06)' : '0 8px 24px rgba(0,0,0,.22)',
  };

  const cardHeadStyle: CSSProperties = {
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'space-between',
    gap: 10,
    padding: '13px 14px',
    borderBottom: `1px solid ${subtleBorder}`,
  };

  const cardBodyStyle: CSSProperties = {
    display: 'grid',
    gap: 10,
    padding: 12,
  };

  const primaryBtnStyle: CSSProperties = {
    display: 'inline-flex',
    alignItems: 'center',
    justifyContent: 'center',
    height: 32,
    padding: '0 14px',
    border: `1px solid rgba(${accentRgb}, .45)`,
    borderRadius: 8,
    color: accent,
    background: `rgba(${accentRgb}, .12)`,
    font: '600 12px/1 inherit',
    cursor: 'pointer',
    whiteSpace: 'nowrap',
  };

  const linkBtnStyle = (active: boolean): CSSProperties => ({
    display: 'flex',
    alignItems: 'center',
    justifyContent: 'center',
    height: 28,
    padding: '0 8px',
    border: `1px solid ${active ? `rgba(${accentRgb}, .35)` : subtleBorder}`,
    borderRadius: 7,
    color: active ? accent : theme.muted,
    background: active ? `rgba(${accentRgb}, .08)` : softBg,
    font: '600 10.5px/1 inherit',
    cursor: 'pointer',
    whiteSpace: 'nowrap',
  });

  const modes: Array<{ id: CardMode; title: string; subtitle: string }> = [
    { id: 'full', title: 'Full', subtitle: 'Карточка' },
    { id: 'button', title: 'Button', subtitle: 'Кнопка' },
    { id: 'eclipse', title: 'Eclipse', subtitle: 'Иконка' },
  ];

  const pillStyle: CSSProperties = {
    flex: '0 0 auto',
    padding: '4px 9px',
    borderRadius: 99,
    border: `1px solid rgba(${accentRgb}, .32)`,
    background: `rgba(${accentRgb}, .1)`,
    color: accent,
    fontSize: 10.5,
    fontWeight: 700,
    whiteSpace: 'nowrap',
  };

  return (
    <div
      style={{
        display: 'grid',
        gap: 12,
        padding: '10px 10px 22px',
        background: theme.bg,
        color: theme.text,
        borderRadius: 12,
        boxSizing: 'border-box',
      }}
    >
      {/* Шапка */}
      <section
        style={{
          ...cardStyle,
          padding: '14px',
          background: theme.id === 'oled'
            ? theme.panel
            : `radial-gradient(circle at 0 0, rgba(${accentRgb}, .16), transparent 55%), ${theme.panel}`,
        }}
      >
        <div style={{ display: 'flex', alignItems: 'center', gap: 11 }}>
          <div
            style={{
              display: 'grid',
              placeItems: 'center',
              flex: '0 0 38px',
              width: 38,
              height: 38,
              borderRadius: 10,
              border: `1px solid rgba(${accentRgb}, .34)`,
              background: `rgba(${accentRgb}, .12)`,
            }}
          >
            <EclipseLogo color={accent} size={22} />
          </div>
          <div style={{ minWidth: 0, flex: 1 }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 7, flexWrap: 'wrap' }}>
              <h2 style={{ margin: 0, fontSize: 15.5, fontWeight: 700, color: theme.text }}>
                Eclipse Manifest
              </h2>
              <span style={pillStyle}>v6.0.0</span>
            </div>
            <p style={{ margin: '3px 0 0', fontSize: 11, color: theme.muted, lineHeight: 1.35 }}>
              Манифесты, темы и настройки карточки в Steam
            </p>
          </div>
        </div>
      </section>

      {!storageOk && (
        <div
          role="alert"
          style={{
            padding: '10px 12px',
            borderRadius: 9,
            border: `1px solid ${danger}55`,
            background: `${danger}18`,
            color: danger,
            fontSize: 11.5,
            lineHeight: 1.4,
          }}
        >
          Хранилище плагина недоступно. Проверьте папку <code>EclipseManifest</code> в LocalAppData и перезапустите Steam.
        </div>
      )}

      {message && (
        <div
          role="status"
          style={{
            padding: '9px 11px',
            borderRadius: 9,
            border: `1px solid ${messageError ? `${danger}55` : `rgba(${accentRgb}, .32)`}`,
            background: messageError ? `${danger}16` : `rgba(${accentRgb}, .1)`,
            color: messageError ? danger : accent,
            fontSize: 11.5,
            lineHeight: 1.35,
          }}
        >
          {message}
        </div>
      )}

      {/* Сервис манифестов */}
      <section style={cardStyle}>
        <div style={cardHeadStyle}>
          <div style={{ minWidth: 0 }}>
            <strong style={{ display: 'block', fontSize: 13, color: theme.text }}>Сервис манифестов</strong>
            <span style={{ display: 'block', marginTop: 2, fontSize: 11, color: theme.muted }}>
              Источник и личный API-ключ
            </span>
          </div>
          <span style={pillStyle}>{service === 'hubcap' ? 'HubCap' : 'Ryuu'}</span>
        </div>

        <div style={cardBodyStyle}>
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 8 }}>
            {(['ryuu', 'hubcap'] as ManifestService[]).map((svc) => {
              const active = service === svc;
              const configured = svc === 'hubcap' ? hasHubcapKey : hasRyuuKey;
              return (
                <button
                  key={svc}
                  type="button"
                  onClick={() => setService(svc)}
                  style={{
                    display: 'grid',
                    gap: 4,
                    padding: '10px 11px',
                    borderRadius: 9,
                    border: `1px solid ${active ? `rgba(${accentRgb}, .45)` : subtleBorder}`,
                    background: active ? `rgba(${accentRgb}, .1)` : softBg,
                    color: theme.text,
                    textAlign: 'left',
                    cursor: 'pointer',
                    font: 'inherit',
                  }}
                >
                  <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 6 }}>
                    <strong style={{ fontSize: 12.5 }}>{svc === 'hubcap' ? 'HubCap' : 'Ryuu'}</strong>
                    <span
                      title={configured ? 'Ключ сохранён' : 'Ключ не указан'}
                      style={{
                        width: 7,
                        height: 7,
                        borderRadius: '50%',
                        background: configured ? success : theme.muted,
                        opacity: configured ? 1 : 0.4,
                      }}
                    />
                  </div>
                  <span style={{ fontSize: 10, color: theme.muted }}>
                    {svc === 'hubcap' ? 'Bearer API-ключ' : 'X-Auth-Key'}
                  </span>
                </button>
              );
            })}
          </div>

          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 8 }}>
            <div style={{ display: 'grid', gap: 5 }}>
              <button type="button" style={linkBtnStyle(service === 'ryuu')} onClick={() => openExternalPage(KEY_PAGES.ryuu)}>
                Ключ Ryuu
              </button>
              <button type="button" style={linkBtnStyle(false)} onClick={() => openExternalPage(DISCORD_PAGES.ryuu)}>
                Discord Ryuu
              </button>
            </div>
            <div style={{ display: 'grid', gap: 5 }}>
              <button type="button" style={linkBtnStyle(service === 'hubcap')} onClick={() => openExternalPage(KEY_PAGES.hubcap)}>
                Ключ HubCap
              </button>
              <button type="button" style={linkBtnStyle(false)} onClick={() => openExternalPage(DISCORD_PAGES.hubcap)}>
                Discord HubCap
              </button>
            </div>
          </div>

          <label style={{ display: 'grid', gap: 6 }}>
            <span style={{ fontSize: 11, fontWeight: 600, color: theme.muted }}>
              API-ключ {service === 'hubcap' ? 'HubCap' : 'Ryuu'}
            </span>
            <input
              type="password"
              value={service === 'hubcap' ? hubcapKey : ryuuKey}
              autoComplete="off"
              spellCheck={false}
              placeholder={(service === 'hubcap' ? hasHubcapKey : hasRyuuKey)
                ? 'Сохранён — введите новый для замены'
                : 'Вставьте личный API-ключ'}
              style={{
                width: '100%',
                boxSizing: 'border-box',
                height: 36,
                padding: '0 11px',
                borderRadius: 8,
                border: `1px solid ${subtleBorder}`,
                background: theme.light ? '#ffffff' : 'rgba(0,0,0,.28)',
                color: theme.text,
                fontFamily: 'Consolas, monospace',
                fontSize: 11.5,
                outline: 'none',
              }}
              onChange={(event) => {
                if (service === 'hubcap') setHubcapKey(event.currentTarget.value);
                else setRyuuKey(event.currentTarget.value);
              }}
            />
          </label>

          <button
            type="button"
            style={{ ...primaryBtnStyle, width: '100%', height: 34 }}
            disabled={savingService || !storageOk}
            onClick={() => void saveManifestService()}
          >
            {savingService ? 'Сохранение…' : 'Сохранить настройки сервиса'}
          </button>
          <span style={{ fontSize: 10.5, color: theme.muted, lineHeight: 1.35, textAlign: 'center' }}>
            Шифруется через DPAPI и хранится только локально
          </span>
        </div>
      </section>

      {/* Установленные манифесты */}
      <section style={cardStyle}>
        <div style={cardHeadStyle}>
          <div style={{ minWidth: 0 }}>
            <strong style={{ display: 'block', fontSize: 13, color: theme.text }}>Установленные манифесты</strong>
            <span style={{ display: 'block', marginTop: 2, fontSize: 11, color: theme.muted }}>
              {loading ? 'Загрузка…' : `Игр установлено: ${installedGames.length}`}
            </span>
          </div>
          <span style={pillStyle}>{installedGames.length}</span>
        </div>

        <div style={cardBodyStyle}>
          <label
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              height: 34,
              padding: '0 10px',
              borderRadius: 8,
              border: `1px solid rgba(${accentRgb}, .28)`,
              background: theme.light ? '#ffffff' : 'rgba(0,0,0,.26)',
              color: accent,
            }}
          >
            <svg width="14" height="14" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.9" aria-hidden="true">
              <circle cx="8" cy="8" r="5.5" />
              <path d="M12 12l5 5" />
            </svg>
            <input
              type="search"
              aria-label="Поиск по названию или AppID"
              placeholder="Поиск по названию или AppID"
              autoComplete="off"
              value={query}
              onChange={(event) => {
                setQuery(event.currentTarget.value);
                setConfirmingAppId('');
                setPage(0);
              }}
              style={{
                minWidth: 0,
                flex: 1,
                padding: 0,
                border: 'none',
                outline: 'none',
                background: 'none',
                color: theme.text,
                font: 'inherit',
                fontSize: 11.5,
              }}
            />
          </label>

          {matches.length > PAGE_SIZE && (
            <nav style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 11, color: theme.muted }} aria-label="Страницы манифестов">
              <span style={{ flex: 1 }}>{start + 1}–{start + visibleGames.length} из {matches.length}</span>
              <button
                type="button"
                aria-label="Предыдущая страница"
                disabled={current === 0}
                onClick={() => { setConfirmingAppId(''); setPage(current - 1); }}
                style={{ ...linkBtnStyle(false), width: 28, padding: 0, opacity: current === 0 ? 0.35 : 1 }}
              >‹</button>
              <b style={{ minWidth: 36, textAlign: 'center', color: theme.text }}>{current + 1}/{pages}</b>
              <button
                type="button"
                aria-label="Следующая страница"
                disabled={current + 1 >= pages}
                onClick={() => { setConfirmingAppId(''); setPage(current + 1); }}
                style={{ ...linkBtnStyle(false), width: 28, padding: 0, opacity: current + 1 >= pages ? 0.35 : 1 }}
              >›</button>
            </nav>
          )}

          {!loading && !matches.length && (
            <div role="status" style={{ padding: '14px 8px', textAlign: 'center', fontSize: 11.5, color: theme.muted }}>
              {installedGames.length ? 'Ничего не найдено' : 'Установленных манифестов пока нет'}
            </div>
          )}

          {visibleGames.map((game) => {
            const confirming = confirmingAppId === String(game.appid);
            const busy = busyAppId === String(game.appid);
            return (
              <article
                key={game.appid}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 9,
                  padding: '9px 10px',
                  borderRadius: 9,
                  border: `1px solid ${subtleBorder}`,
                  background: softBg,
                }}
              >
                <div
                  style={{
                    display: 'grid',
                    placeItems: 'center',
                    flex: '0 0 28px',
                    width: 28,
                    height: 28,
                    borderRadius: 7,
                    color: game.missingLua ? '#f59e0b' : success,
                    background: game.missingLua ? 'rgba(245,158,11,.14)' : `${success}1c`,
                    fontSize: 13,
                    fontWeight: 800,
                  }}
                >
                  {game.missingLua ? '!' : '✓'}
                </div>
                <div style={{ minWidth: 0, flex: 1 }}>
                  <strong
                    style={{
                      display: 'block',
                      overflow: 'hidden',
                      textOverflow: 'ellipsis',
                      whiteSpace: 'nowrap',
                      fontSize: 12,
                      color: theme.text,
                    }}
                  >
                    {game.name || `AppID ${game.appid}`}
                  </strong>
                  <span style={{ display: 'block', marginTop: 2, fontSize: 10, color: theme.muted }}>
                    {game.appid} · Lua: {game.luaCount || 0} · Man: {game.manifestCount || 0}
                  </span>
                </div>
                <button
                  type="button"
                  disabled={Boolean(busyAppId)}
                  onClick={() => void removeGame(String(game.appid))}
                  style={{
                    flex: '0 0 auto',
                    height: 26,
                    padding: '0 9px',
                    borderRadius: 7,
                    border: `1px solid ${danger}44`,
                    background: confirming ? `${danger}2a` : `${danger}14`,
                    color: danger,
                    font: '600 10.5px/1 inherit',
                    cursor: 'pointer',
                    whiteSpace: 'nowrap',
                  }}
                >
                  {busy ? '…' : confirming ? 'Точно?' : 'Удалить'}
                </button>
              </article>
            );
          })}
        </div>
      </section>

      {/* Вид карточки */}
      <section style={cardStyle}>
        <div style={cardHeadStyle}>
          <div style={{ minWidth: 0 }}>
            <strong style={{ display: 'block', fontSize: 13, color: theme.text }}>Вид карточки</strong>
            <span style={{ display: 'block', marginTop: 2, fontSize: 11, color: theme.muted }}>
              Размер блока на странице игры
            </span>
          </div>
        </div>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(3, minmax(0, 1fr))', gap: 8, padding: 12 }}>
          {modes.map((mode) => {
            const isActive = cardMode === mode.id || (mode.id === 'eclipse' && cardMode === 'crocodile');
            return (
              <button
                key={mode.id}
                type="button"
                disabled={loading || savingMode}
                onClick={() => void changeCardMode(mode.id)}
                style={{
                  display: 'grid',
                  placeItems: 'center',
                  gap: 5,
                  padding: '10px 6px',
                  borderRadius: 9,
                  border: `1px solid ${isActive ? `rgba(${accentRgb}, .5)` : subtleBorder}`,
                  background: isActive ? `rgba(${accentRgb}, .1)` : softBg,
                  color: isActive ? theme.text : theme.muted,
                  cursor: 'pointer',
                  font: 'inherit',
                  boxShadow: isActive ? `0 0 12px rgba(${accentRgb}, .16)` : 'none',
                }}
              >
                <ModePreview mode={mode.id} color={isActive ? accent : theme.muted} muted={theme.muted} />
                <strong style={{ fontSize: 11.5 }}>{mode.title}</strong>
                <span style={{ fontSize: 9.5, opacity: 0.85 }}>{mode.subtitle}</span>
              </button>
            );
          })}
        </div>
      </section>

      {/* Темы оформления (все 14 тем Eclipse Studio) */}
      <section style={cardStyle}>
        <div style={cardHeadStyle}>
          <div style={{ minWidth: 0 }}>
            <strong style={{ display: 'block', fontSize: 13, color: theme.text }}>Тема оформления</strong>
            <span style={{ display: 'block', marginTop: 2, fontSize: 11, color: theme.muted }}>
              Все 14 тем Eclipse Studio
            </span>
          </div>
          <span style={pillStyle}>{theme.name}</span>
        </div>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 7, padding: 12 }}>
          {THEMES.map((item) => {
            const active = currentTheme === item.id;
            return (
              <button
                key={item.id}
                type="button"
                title={item.name}
                disabled={loading || savingMode}
                onClick={() => void changeTheme(item.id)}
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 8,
                  padding: '7px 9px',
                  borderRadius: 9,
                  border: `1px solid ${active ? `rgba(${accentRgb}, .6)` : subtleBorder}`,
                  background: active ? `rgba(${accentRgb}, .1)` : softBg,
                  color: active ? theme.text : theme.muted,
                  cursor: 'pointer',
                  font: 'inherit',
                  textAlign: 'left',
                  minWidth: 0,
                }}
              >
                <span
                  aria-hidden="true"
                  style={{
                    flex: '0 0 22px',
                    width: 22,
                    height: 16,
                    borderRadius: 5,
                    background: `linear-gradient(135deg, ${item.bg} 0%, ${item.panel} 65%, ${active ? accent : item.border} 100%)`,
                    border: `1px solid ${item.light ? 'rgba(15,23,42,.22)' : 'rgba(255,255,255,.18)'}`,
                  }}
                />
                <span
                  style={{
                    fontSize: 11.5,
                    fontWeight: active ? 700 : 500,
                    overflow: 'hidden',
                    textOverflow: 'ellipsis',
                    whiteSpace: 'nowrap',
                  }}
                >
                  {item.name}
                </span>
              </button>
            );
          })}
        </div>
      </section>

      {/* Акцентный цвет (все 12 акцентов Eclipse Studio) */}
      <section style={cardStyle}>
        <div style={cardHeadStyle}>
          <div style={{ minWidth: 0 }}>
            <strong style={{ display: 'block', fontSize: 13, color: theme.text }}>Акцентный цвет</strong>
            <span style={{ display: 'block', marginTop: 2, fontSize: 11, color: theme.muted }}>
              12 акцентов с автоконтрастом
            </span>
          </div>
          <span style={pillStyle}>{accentObj.name}</span>
        </div>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(6, minmax(0, 1fr))', gap: 7, padding: 12 }}>
          {ACCENTS.map((item) => {
            const color = theme.light ? item.light : item.dark;
            const active = currentAccent === item.id;
            return (
              <button
                key={item.id}
                type="button"
                title={item.name}
                aria-label={item.name}
                disabled={loading || savingMode}
                onClick={() => void changeAccent(item.id)}
                style={{
                  display: 'grid',
                  placeItems: 'center',
                  height: 36,
                  padding: 0,
                  borderRadius: 9,
                  border: `1.5px solid ${active ? color : subtleBorder}`,
                  background: active ? `rgba(${hexToRgb(color)}, .14)` : softBg,
                  boxShadow: active ? `0 0 12px ${color}44` : 'none',
                  cursor: 'pointer',
                }}
              >
                <span
                  style={{
                    width: 16,
                    height: 16,
                    borderRadius: '50%',
                    background: color,
                    border: item.id === 'white' && theme.light ? '1px solid rgba(15,23,42,.25)' : 'none',
                    boxShadow: active ? `0 0 8px ${color}` : 'none',
                  }}
                />
              </button>
            );
          })}
        </div>
      </section>
    </div>
  );
}

export default definePlugin(() => ({
  title: 'Eclipse Manifest',
  icon: (
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <circle cx="12" cy="12" r="9" fill="currentColor" />
      <circle cx="15.5" cy="9.5" r="7" fill="#0b0d12" opacity="0.82" />
    </svg>
  ),
  content: <PluginContent />,
}));
