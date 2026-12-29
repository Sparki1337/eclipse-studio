// contracts — статические проверки контрактов: IPC, i18n, CSS-переменные, хранилище, DOM id, пути
const fs=require('node:fs'),path=require('node:path'),cp=require('node:child_process'),assert=require('node:assert/strict');
const root=path.resolve(__dirname,'..');
const files=(dir,ext)=>fs.readdirSync(dir,{recursive:true}).filter(n=>n.endsWith(ext)).map(n=>path.join(dir,n));
const rel=p=>path.relative(root,p).split(path.sep).join('/');
const lib=fs.readFileSync(path.join(root,'src-tauri/src/lib.rs'),'utf8');
const commands=[...lib.match(/generate_handler!\[([\s\S]*?)\]/)[1].matchAll(/(?:\w+::)*(\w+)\s*,?/g)].map(m=>m[1]);
assert.equal(new Set(commands).size,commands.length,'Повтор команды в обработчике');

// Динамические вызовы call/invoke с явным allowlist (ключ: файл + отсортированные имена команд)
const DYNAMIC_CALL_ALLOWLIST=new Set([
 'ui/features/dlc.js: install_dlc_unlocker,install_smaki',
 'ui/features/dlc.js: uninstall_dlc_unlocker,uninstall_smaki',
 'ui/features/steam-patch.js: steam_patch_apply,steam_patch_restore',
]);
function firstArgument(text){
 let quote=null,depth=0,brace=0;
 for(let i=0;i<text.length;i++){
  const ch=text[i];
  if(quote){
   if(ch==='\\'){i++;continue;}
   if(quote==='`'&&ch==='$'&&text[i+1]==='{'){brace++;i++;continue;}
   if(quote==='`'&&ch==='}'&&brace>0){brace--;continue;}
   if(ch===quote&&brace===0)quote=null;
   continue;
  }
  if(ch==='"'||ch==="'"||ch==='`'){quote=ch;continue;}
  if(ch==='('||ch==='['||ch==='{'){depth++;continue;}
  if(ch===')'||ch===']'||ch==='}'){depth--;continue;}
  if(ch===','&&depth===0)return text.slice(0,i);
 }
 return text;
}
function stringLiterals(expr){
 const values=[];
 for(const m of expr.matchAll(/"((?:[^"\\]|\\.)*)"|'((?:[^'\\]|\\.)*)'|`((?:[^`\\$]|\\.)*)`/g)){
  values.push(m[1]??m[2]??m[3]);
 }
 return values;
}
function checkCalls(js,file){
 let count=0;
 const re=/(?<![\w$.])(?:call|invoke)\s*\(/g;
 let m;
 while((m=re.exec(js))){
  let i=re.lastIndex,depth=1,quote=null;
  const start=i;
  while(i<js.length&&depth>0){
   const ch=js[i];
   if(quote){
    if(ch==='\\'){i+=2;continue;}
    if(quote==='`'&&ch==='$'&&js[i+1]==='{'){let b=1;i+=2;while(i<js.length&&b>0){if(js[i]==='{')b++;else if(js[i]==='}')b--;i++;}continue;}
    if(ch===quote)quote=null;
   }else if(ch==='"'||ch==="'"||ch==='`')quote=ch;
   else if(ch==='(')depth++;
   else if(ch===')')depth--;
   i++;
  }
  const arg=firstArgument(js.slice(start,i-1)).trim();
  if(!arg)continue;
  const literal=/^"(?:[^"\\]|\\.)*"$/.test(arg)||/^'(?:[^'\\]|\\.)*'$/.test(arg);
  const template=/^`(?:[^`\\$]|\\.)*`$/.test(arg);
  if(literal||template){
   const name=arg.slice(1,-1);
   assert(commands.includes(name),`${file}: ${name} не зарегистрирована`);
   count++;
   continue;
  }
  const names=stringLiterals(arg);
  if(names.length){
   for(const name of names)assert(commands.includes(name),`${file}: ${name} не зарегистрирована`);
   const key=`${file}: ${[...names].sort().join(',')}`;
   assert(DYNAMIC_CALL_ALLOWLIST.has(key),`${file}: динамический вызов не в allowlist (${key})`);
   count+=names.length;
  }else if(arg.startsWith('`')){
   assert(false,`${file}: динамический шаблонный вызов не в allowlist (${arg})`);
  }
 }
 return count;
}
let count=0;
for(const file of files(path.join(root,'ui'),'.js')){
 const js=fs.readFileSync(file,'utf8');cp.execFileSync(process.execPath,['--check',file]);
 count+=checkCalls(js,rel(file));
 if(path.basename(file)!=='storage.js')assert(!/\blocalStorage\b/.test(js),`${file}: обход защищённого хранилища`);
 assert(!/\bapiKey\s*:/.test(js),`${file}: API-ключ не должен передаваться из UI`);
}
for (const file of [...files(path.join(root,'scripts'),'.js'),...files(path.join(root,'scripts'),'.cjs')]) cp.execFileSync(process.execPath,['--check',file]);
for (const name of ['ui_dev_server.js','capture_all_screenshots.js']) {
 const source=fs.readFileSync(path.join(root,'scripts',name),'utf8');
 assert(source.includes('dev-mock.cjs') && !source.includes('window.__TAURI__ ='), `${name}: требуется общий мок, не отдельная копия`);
}
const html=fs.readFileSync(path.join(root,'ui/index.html'),'utf8');const ids=[...html.matchAll(/\bid="([^"]+)"/g)].map(m=>m[1]);assert.equal(new Set(ids).size,ids.length,'Повтор HTML id');
const registeredBodies=files(path.join(root,'src-tauri/src'),'.rs').map(f=>fs.readFileSync(f,'utf8')).join('\n');
for(const name of commands)assert(new RegExp(`(?:async\\s+)?fn\\s+${name}\\s*\\(`).test(registeredBodies),`${name}: нет функции Rust`);
assert(!html.includes('app_check_update'));assert(html.includes('aria-describedby="modal-message"'));
// В исходниках нет сборочного ключа; значение готовится приватно в OUT_DIR.
const ryuuAuth=fs.readFileSync(path.join(root,'src-tauri/src/ryuu_auth.rs'),'utf8');
const ryuuBuild=fs.readFileSync(path.join(root,'src-tauri/build.rs'),'utf8');
assert(ryuuAuth.includes('include_str!(concat!(env!("OUT_DIR"), "/ryuu-builtin-key.txt"))'),'Ключ должен подключаться из приватного сборочного файла');
assert(!/const CROCODILE_GENA_STUDIO_KEY:\s*&str\s*=\s*"[^"]+";/.test(ryuuAuth.split('#[cfg(test)]')[0]),'Ключ нельзя хранить строковым литералом в исходниках');
assert(ryuuBuild.includes('ECLIPSE_RYUU_BUILTIN_KEY') && ryuuBuild.includes('../.secrets/ryuu-key.txt'),'Не заданы приватные источники сборочного ключа');
assert(!/println!\([^;]*cargo:rustc-env/.test(ryuuBuild),'Нельзя выводить ключ через cargo:rustc-env');
const prepareCall=ryuuBuild.indexOf('if let Err(message) = prepare_ryuu_key()');
assert(prepareCall>=0 && prepareCall<ryuuBuild.indexOf('if std::env::var("PROFILE")'),'Ключ должен подготавливаться во всех профилях');
const ignore=fs.readFileSync(path.join(root,'.gitignore'),'utf8');
assert(ignore.includes('/.secrets/') && ignore.includes('ryuu-builtin-key.txt'),'Приватные файлы должны игнорироваться Git');
const secureState=fs.readFileSync(path.join(root,'src-tauri/src/secure_state.rs'),'utf8');
const ryuuBackend=fs.readFileSync(path.join(root,'src-tauri/src/ryuu.rs'),'utf8');
assert(secureState.includes('crate::ryuu_auth::resolve_key('),'Ryuu обходит выбор источника ключа');
assert.equal([...ryuuBackend.matchAll(/crate::secure_state::secret\(&app, "ryuu"\)/g)].length,3,'Поиск, скачивание и квота Ryuu должны использовать общий источник ключа');
assert(ryuuBackend.includes('request.header("X-Auth-Key", key)'),'Изменился заголовок авторизации Ryuu');

// i18n: дубли ключей EN и русские строки без перевода
const i18n=require('../scripts/check-i18n.cjs');
const dictionary=i18n.loadDictionary();
assert.equal(dictionary.duplicates.length,0,`i18n.js: дубли ключей EN (${dictionary.duplicates.length}): ${dictionary.duplicates.slice(0,20).join('; ')}`);
const i18nGaps=i18n.collectGaps(dictionary);
assert.equal(i18nGaps.length,0,`i18n: нет перевода для ${i18nGaps.length} строк:\n${i18nGaps.slice(0,40).map(g=>`  ${g.file}: ${JSON.stringify(g.value)}`).join('\n')}${i18nGaps.length>40?'\n  …':''}`);

// CSS-переменные: все var(--x) должны быть где-то определены
const cssFiles=files(path.join(root,'ui'),'.css');
const cssDefined=new Set();
const cssUsed=new Map();
for(const file of cssFiles){
 const css=fs.readFileSync(file,'utf8');
 for(const [,name] of css.matchAll(/(--[a-zA-Z0-9_-]+)\s*:/g))cssDefined.add(name);
 for(const [,name] of css.matchAll(/var\(\s*(--[a-zA-Z0-9_-]+)/g)){
  if(!cssUsed.has(name))cssUsed.set(name,new Set());
  cssUsed.get(name).add(rel(file));
 }
}
for(const file of [...files(path.join(root,'ui'),'.js'),...files(path.join(root,'ui'),'.html')]){
 const text=fs.readFileSync(file,'utf8');
 for(const [,name] of text.matchAll(/setProperty\(\s*["'](--[a-zA-Z0-9_-]+)/g))cssDefined.add(name);
 for(const [,name] of text.matchAll(/["'](--[a-zA-Z0-9_-]+)["']\s*:/g))cssDefined.add(name);
 for(const [,name] of text.matchAll(/style\s*=\s*["'][^"']*?(--[a-zA-Z0-9_-]+)\s*:/g))cssDefined.add(name);
}
// Необязательные переменные с fallback в var(...)
const CSS_VAR_ALLOWLIST=new Set(['--ease','--font-mono','--text-dim']);
const missingCssVars=[...cssUsed.keys()].filter(name=>!cssDefined.has(name)&&!CSS_VAR_ALLOWLIST.has(name)).sort();
assert.equal(missingCssVars.length,0,`CSS: не определены переменные: ${missingCssVars.map(name=>`${name} (${[...cssUsed.get(name)].join(', ')})`).join('; ')}`);

// Пути: вшитые файлы, ресурсы Tauri, подключения UI и команды сборки должны существовать
let pathCount=0;const need=(target,where)=>{assert(fs.existsSync(target),`${where}: не найден ${rel(target)}`);pathCount++;};
const crateDir=file=>{let dir=path.dirname(file);while(!fs.existsSync(path.join(dir,'Cargo.toml'))&&dir!==root)dir=path.dirname(dir);return dir;};
const local=ref=>!/^(?:[a-z][\w+.-]*:|#|\/\/)/i.test(ref);
for(const file of ['src-tauri/src','eclipse-hv/src','tests/safety-core/src'].flatMap(dir=>files(path.join(root,dir),'.rs'))){
 const rs=fs.readFileSync(file,'utf8');
 for(const [,literal,fromCrate] of rs.matchAll(/include_(?:bytes|str)!\(\s*(?:"([^"]+)"|concat!\(\s*env!\("CARGO_MANIFEST_DIR"\)\s*,\s*"([^"]+)"\s*\))/g))need(literal?path.resolve(path.dirname(file),literal):path.join(crateDir(file),fromCrate),rel(file));
 for(const [,target] of rs.matchAll(/#\[path\s*=\s*"([^"]+)"\]/g))need(path.resolve(path.dirname(file),target),rel(file));
}
const tauriDir=path.join(root,'src-tauri'),tauri=JSON.parse(fs.readFileSync(path.join(tauriDir,'tauri.conf.json'),'utf8'));
need(path.join(tauriDir,tauri.build.frontendDist,'index.html'),'tauri.conf.json → build.frontendDist');
for(const icon of tauri.bundle?.icon||[])need(path.join(tauriDir,icon),'tauri.conf.json → bundle.icon');
const resources=tauri.bundle?.resources||{};for(const source of Array.isArray(resources)?resources:Object.keys(resources))if(!source.includes('*'))need(path.join(tauriDir,source),'tauri.conf.json → bundle.resources');
const uiDir=path.join(root,'ui'),loaded=new Set();
for(const [,ref] of html.matchAll(/\s(?:src|href)="([^"]+)"/g))if(local(ref)){const target=path.join(uiDir,ref.split(/[?#]/)[0]);need(target,'ui/index.html');loaded.add(target);}
const loaderFile=[...loaded].find(file=>path.basename(file)==='loader.js');assert(loaderFile,'ui/index.html: не подключён loader.js');
const modules=JSON.parse(fs.readFileSync(loaderFile,'utf8').match(/for \(const source of (\[[^\]]*\])\)/)[1]);
for(const name of modules){const target=path.join(uiDir,name);need(target,rel(loaderFile));loaded.add(target);}
// Отдельные страницы (например, умное меню Проводника) подключают свои модули напрямую
for(const page of files(uiDir,'.html')){
 const text=fs.readFileSync(page,'utf8');
 for(const [,ref] of text.matchAll(/\s(?:src|href)="([^"]+)"/g))if(local(ref)){const target=path.join(uiDir,ref.split(/[?#]/)[0]);need(target,rel(page));loaded.add(target);}
}
for(const file of files(uiDir,'.js'))assert(loaded.has(file),`${rel(file)}: модуль не подключён в index.html или ${rel(loaderFile)}`);
for(const file of files(uiDir,'.css')){const css=fs.readFileSync(file,'utf8');for(const [,ref] of css.matchAll(/(?:url\(\s*['"]?|@import\s+['"])([^'")\s]+)/g))if(local(ref))need(path.resolve(path.dirname(file),ref.split(/[?#]/)[0]),rel(file));}
for(const file of files(uiDir,'.js'))for(const [,ref] of fs.readFileSync(file,'utf8').matchAll(/["'`](\.\/[\w./-]+\.(?:png|jpe?g|gif|svg|ico|webp|ttf|woff2?|mp3|wav|ogg))["'`]/g))need(path.join(uiDir,ref),rel(file));
const commandPaths=(text,base,where)=>{
 for(const [,ref] of text.matchAll(/\b(?:node|python)\s+((?:\.\.\/)*[\w.-]+(?:\/[\w.-]+)+\.(?:c?js|py))/g))need(path.resolve(base,ref),where);
 for(const [,ref] of text.matchAll(/--(?:prefix|manifest-path)\s+([\w./-]+)/g))need(path.resolve(base,ref),where);
};
commandPaths(JSON.stringify(JSON.parse(fs.readFileSync(path.join(root,'package.json'),'utf8')).scripts),root,'package.json');
commandPaths(JSON.stringify(JSON.parse(fs.readFileSync(path.join(root,'eclipse-manifest/package.json'),'utf8')).scripts),path.join(root,'eclipse-manifest'),'eclipse-manifest/package.json');
if(fs.existsSync(path.join(root,'.github/workflows')))for(const file of files(path.join(root,'.github/workflows'),'.yml'))commandPaths(fs.readFileSync(file,'utf8'),root,rel(file));
console.log(`Контракты: ${commands.length} команд Rust; ${count} вызовов; синтаксис JS; уникальные id; изоляция хранилища; i18n; CSS-переменные; ${pathCount} путей ресурсов и подключений — OK`);
