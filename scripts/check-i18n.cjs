// check-i18n — статическая проверка словаря EN и покрытия русских строк интерфейса.
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const root = path.resolve(__dirname, '..');

function decodeJsString(raw) {
  try {
    return JSON.parse(`"${raw.replace(/\\'/g, "'")}"`);
  } catch (_) {
    return raw;
  }
}

function loadDictionary() {
  const source = fs.readFileSync(path.join(root, 'ui/core/i18n.js'), 'utf8');
  const start = source.indexOf('const EN = {');
  const end = source.indexOf('const textRecords');
  if (start < 0 || end < 0) throw new Error('i18n.js: не найдены словари EN/PATTERNS/FRAGMENTS');
  const slice = source.slice(start, end);
  const harness = `${slice}
function translateBody(source) {
  if (!source) return source;
  if (Object.prototype.hasOwnProperty.call(EN, source)) return EN[source];
  for (const [pattern, render] of PATTERNS) {
    const match = source.match(pattern);
    if (match) return render(...match);
  }
  let translated = source;
  for (const [from, to] of FRAGMENTS) translated = translated.replaceAll(from, to);
  return translated;
}
({ EN, BACKEND_PREFIXES, PATTERNS, FRAGMENTS, translateBody });`;
  const context = vm.createContext({});
  let dictionary;
  try {
    dictionary = vm.runInContext(harness, context);
  } catch (error) {
    throw new Error(`i18n.js: не удалось разобрать словари EN/PATTERNS/FRAGMENTS: ${error.message}`);
  }
  if (!dictionary?.EN || !Array.isArray(dictionary.PATTERNS) || !Array.isArray(dictionary.FRAGMENTS)) {
    throw new Error('i18n.js: словари EN/PATTERNS/FRAGMENTS имеют неверный формат');
  }

  // Дубли ключей в литерале EN (JS молча перезаписывает их)
  const enBlock = source.slice(start, source.indexOf('const BACKEND_PREFIXES'));
  const seen = new Set();
  const duplicates = [];
  for (const line of enBlock.split(/\r?\n/)) {
    const match = line.match(/^\s*"((?:[^"\\]|\\.)*)"\s*:/);
    if (!match) continue;
    const key = decodeJsString(match[1]);
    if (seen.has(key)) duplicates.push(key);
    seen.add(key);
  }
  // Дубли регулярных выражений в PATTERNS
  const patternsStart = source.indexOf('const PATTERNS = [');
  const patternsEnd = patternsStart >= 0 ? source.indexOf('const FRAGMENTS', patternsStart) : -1;
  const patternDuplicates = [];
  if (patternsStart >= 0 && patternsEnd > patternsStart) {
    const seenPatterns = new Set();
    for (const line of source.slice(patternsStart, patternsEnd).split(/\r?\n/)) {
      const match = line.match(/^\s*\[\s*(\/.+\/[a-z]*)\s*,/);
      if (!match) continue;
      if (seenPatterns.has(match[1])) patternDuplicates.push(match[1]);
      seenPatterns.add(match[1]);
    }
  }
  return { ...dictionary, duplicates, patternDuplicates };
}

const REGEX_PREFIX_CHARS = new Set(['(', ',', '=', ':', '[', '!', '&', '|', '?', '{', '}', ';', '\n', '']);
const REGEX_PREFIX_WORDS = new Set(['return', 'typeof', 'case', 'in', 'of', 'new', 'delete', 'void', 'throw', 'else', 'do', 'yield', 'await']);

// Извлекает строковые литералы JS, пропуская комментарии и регулярные выражения.
function extractJsStrings(source) {
  const results = [];
  let i = 0;
  const n = source.length;
  let lastToken = '';

  function readQuoted(quote) {
    let value = '';
    i++;
    while (i < n) {
      const ch = source[i];
      if (ch === '\\') {
        const next = source[i + 1];
        if (next === 'n') value += '\n';
        else if (next === 't') value += '\t';
        else if (next === 'r') value += '\r';
        else if (next === '\n') { /* перенос строки */ }
        else if (next !== undefined) value += next;
        i += 2;
        continue;
      }
      if (ch === quote) { i++; break; }
      value += ch;
      i++;
    }
    return value;
  }

  function skipRegex() {
    i++;
    let inClass = false;
    while (i < n) {
      const ch = source[i];
      if (ch === '\\') { i += 2; continue; }
      if (ch === '[') inClass = true;
      else if (ch === ']') inClass = false;
      else if (ch === '/' && !inClass) { i++; break; }
      else if (ch === '\n') break;
      i++;
    }
    while (i < n && /[a-z]/i.test(source[i])) i++;
  }

  function skipInterpolation() {
    let depth = 0;
    const exprStart = i + 1;
    while (i < n) {
      const ch = source[i];
      if (ch === '{') depth++;
      else if (ch === '}') {
        depth--;
        if (depth === 0) {
          const expr = source.slice(exprStart, i);
          results.push(...extractJsStrings(expr));
          i++;
          return;
        }
      } else if (ch === '"' || ch === "'" || ch === '`') {
        const quote = ch;
        i++;
        while (i < n) {
          if (source[i] === '\\') { i += 2; continue; }
          if (source[i] === quote) { i++; break; }
          i++;
        }
        continue;
      }
      i++;
    }
  }

  function readTemplate() {
    let value = '';
    i++;
    while (i < n) {
      const ch = source[i];
      if (ch === '\\') {
        const next = source[i + 1];
        if (next === 'n') value += '\n';
        else if (next === 't') value += '\t';
        else if (next !== undefined) value += next;
        i += 2;
        continue;
      }
      if (ch === '`') { i++; break; }
      if (ch === '$' && source[i + 1] === '{') {
        i++;
        skipInterpolation();
        value += '\u0001';
        continue;
      }
      value += ch;
      i++;
    }
    return value;
  }

  while (i < n) {
    const ch = source[i];
    if (ch === '/' && source[i + 1] === '/') {
      while (i < n && source[i] !== '\n') i++;
      continue;
    }
    if (ch === '/' && source[i + 1] === '*') {
      i += 2;
      while (i < n && !(source[i] === '*' && source[i + 1] === '/')) i++;
      i += 2;
      continue;
    }
    if (ch === '"' || ch === "'") {
      results.push(readQuoted(ch));
      lastToken = 'string';
      continue;
    }
    if (ch === '`') {
      results.push(readTemplate());
      lastToken = 'string';
      continue;
    }
    if (ch === '/') {
      const canBeRegex = lastToken === '' || lastToken === 'word' || REGEX_PREFIX_CHARS.has(lastToken) || REGEX_PREFIX_WORDS.has(lastToken);
      if (canBeRegex) {
        skipRegex();
        lastToken = 'regex';
        continue;
      }
      lastToken = '/';
      i++;
      continue;
    }
    if (/[A-Za-z_$]/.test(ch)) {
      let word = '';
      while (i < n && /[\w$]/.test(source[i])) { word += source[i]; i++; }
      lastToken = REGEX_PREFIX_WORDS.has(word) ? word : 'word';
      continue;
    }
    if (/\s/.test(ch)) { i++; continue; }
    lastToken = ch;
    i++;
  }
  return results;
}

const SKIP_TAGS = new Set(['script', 'style', 'code', 'pre']);

function extractHtmlStrings(html) {
  const results = [];
  const text = html.replace(/<!--[\s\S]*?-->/g, '');
  const tagRe = /<(\/?)([a-zA-Z][\w-]*)([^>]*)>/g;
  let last = 0;
  let skipDepth = 0;
  const skipStack = [];
  let match;
  const pushText = (chunk) => {
    if (skipDepth > 0) return;
    const cleaned = chunk.replace(/&nbsp;/g, ' ').replace(/&amp;/g, '&').replace(/&lt;/g, '<').replace(/&gt;/g, '>').replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/\s+/g, ' ').trim();
    if (cleaned) results.push(cleaned);
  };
  while ((match = tagRe.exec(text))) {
    pushText(text.slice(last, match.index));
    last = tagRe.lastIndex;
    const closing = match[1] === '/';
    const tag = match[2].toLowerCase();
    const attrs = match[3];
    if (!closing) {
      if (SKIP_TAGS.has(tag) || /\bdata-i18n-skip\b/.test(attrs)) {
        if (!/\/\s*$/.test(attrs)) {
          skipStack.push(tag);
          skipDepth++;
        }
      }
      if (skipDepth === 0) {
        for (const [, , value] of attrs.matchAll(/\b(placeholder|title|aria-label|alt)\s*=\s*"([^"]*)"/g)) {
          results.push(value);
        }
      }
    } else if (skipStack.length && skipStack[skipStack.length - 1] === tag) {
      skipStack.pop();
      skipDepth--;
    }
  }
  pushText(text.slice(last));
  return results;
}

function hasCyrillic(value) {
  return /[А-Яа-яЁё]/.test(value);
}

// Файлы с собственной двуязычной логикой или отладочным выводом не используют i18n.js.
const EXCLUDED_FILES = new Set(['ui/smart-menu.js', 'ui/tray-menu.js', 'ui/core/perf.js']);

// Строки, которые не являются пользовательским текстом (селекторы, команды, пути, отладка).
const ALLOWLIST = [
  /^[a-z0-9_./\\:-]+$/i,
];

function isAllowed(value) {
  return ALLOWLIST.some((rule) => rule.test(value));
}

function isTranslatable(dictionary, value) {
  const trimmed = value.trim();
  if (!trimmed || !hasCyrillic(trimmed)) return true;
  const samples = [trimmed];
  if (trimmed.includes('\u0001')) {
    samples.push(trimmed.replaceAll('\u0001', '0'));
    samples.push(trimmed.replaceAll('\u0001', 'X'));
  }
  for (const sample of samples) {
    const translated = dictionary.translateBody(sample);
    if (!hasCyrillic(translated)) return true;
  }
  return false;
}

// Поисковые ключи и раскладки в search.js — технические данные, не отображаются в интерфейсе.
function searchKeywordStrings(source) {
  const values = new Set();
  for (const [, raw] of source.matchAll(/\bkeys:\s*("(?:[^"\\]|\\.)*"|`(?:[^`\\]|\\.)*`)/g)) {
    values.add(decodeJsString(raw.slice(1, -1)));
  }
  const synonyms = source.match(/const SYNONYMS = \[([\s\S]*?)\n\s*\];/);
  if (synonyms) {
    for (const [, raw] of synonyms[1].matchAll(/"((?:[^"\\]|\\.)*)"/g)) values.add(decodeJsString(raw));
  }
  for (const [, raw] of source.matchAll(/const (?:EN|RU)_LAYOUT = "([^"]*)"/g)) values.add(raw);
  // Нормализация буквы «ё» → «е» в поиске (служебное сравнение символов)
  for (const [, from, to] of source.matchAll(/===\s*"([ёе])"\s*\?\s*"([ёе])"/g)) {
    values.add(from);
    values.add(to);
  }
  return values;
}

// Строки внутри отладочных вызовов (perf/console) не отображаются пользователю.
function debugCallStrings(source) {
  const values = new Set();
  const callRe = /(?:cgsPerf\??\.(?:log|measure|setPhase)|console\.(?:log|warn|error|info|debug))\s*\(/g;
  let match;
  while ((match = callRe.exec(source))) {
    let i = callRe.lastIndex;
    let depth = 1;
    let quote = null;
    const start = i;
    while (i < source.length && depth > 0) {
      const ch = source[i];
      if (quote) {
        if (ch === '\\') { i += 2; continue; }
        if (ch === quote) quote = null;
      } else if (ch === '"' || ch === "'" || ch === '`') {
        quote = ch;
      } else if (ch === '(') depth++;
      else if (ch === ')') depth--;
      i++;
    }
    for (const value of extractJsStrings(source.slice(start, i - 1))) values.add(value);
  }
  return values;
}

function collectGaps(dictionary) {
  const gaps = [];
  const uiDir = path.join(root, 'ui');
  const jsFiles = [];
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.name.endsWith('.js')) jsFiles.push(full);
    }
  };
  walk(uiDir);
  for (const file of jsFiles) {
    const rel = path.relative(root, file).split(path.sep).join('/');
    if (path.basename(file) === 'i18n.js' || EXCLUDED_FILES.has(rel)) continue;
    const source = fs.readFileSync(file, 'utf8');
    const skipValues = rel === 'ui/features/search.js' ? searchKeywordStrings(source) : new Set();
    for (const value of debugCallStrings(source)) skipValues.add(value);
    for (const rawValue of extractJsStrings(source)) {
      if (!hasCyrillic(rawValue)) continue;
      const values = /<[a-z][\s\S]*>/i.test(rawValue) ? extractHtmlStrings(rawValue) : [rawValue];
      for (const value of values) {
        if (!hasCyrillic(value)) continue;
        if (isAllowed(value) || skipValues.has(value)) continue;
        if (!isTranslatable(dictionary, value)) gaps.push({ file: rel, value: value.replace(/\u0001/g, '${…}') });
      }
    }
  }
  const html = fs.readFileSync(path.join(uiDir, 'index.html'), 'utf8');
  for (const value of extractHtmlStrings(html)) {
    if (!hasCyrillic(value)) continue;
    if (isAllowed(value)) continue;
    if (!isTranslatable(dictionary, value)) gaps.push({ file: 'ui/index.html', value });
  }
  return gaps;
}

if (require.main === module) {
  const dictionary = loadDictionary();
  const gaps = collectGaps(dictionary);
  const outIndex = process.argv.indexOf('--out');
  const lines = [`i18n: EN=${Object.keys(dictionary.EN).length}, дублей=${dictionary.duplicates.length}, дублей шаблонов=${dictionary.patternDuplicates.length}, пропусков=${gaps.length}`];
  if (dictionary.duplicates.length) {
    lines.push('Дубли ключей EN:');
    for (const key of dictionary.duplicates) lines.push(`  - ${key}`);
  }
  if (dictionary.patternDuplicates.length) {
    lines.push('Дубли регулярных выражений PATTERNS:');
    for (const key of dictionary.patternDuplicates) lines.push(`  - ${key}`);
  }
  if (gaps.length) {
    lines.push('Строки без перевода:');
    for (const gap of gaps) lines.push(`  - ${gap.file}: ${JSON.stringify(gap.value)}`);
  }
  const report = `${lines.join('\n')}\n`;
  if (outIndex >= 0 && process.argv[outIndex + 1]) {
    fs.writeFileSync(process.argv[outIndex + 1], report, 'utf8');
    console.log(lines[0]);
  } else {
    process.stdout.write(report);
  }
  if (dictionary.duplicates.length || dictionary.patternDuplicates.length || gaps.length) process.exit(1);
}

module.exports = { loadDictionary, collectGaps };
