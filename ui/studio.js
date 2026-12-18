'use strict';

// No remote assets or third-party code. Data from the project is always text.
const app = document.querySelector('#app');
// Embed once per document. Repainting the live preview never copies the image
// into project JSON, undo history or HTML assembled from user-provided strings.
document.documentElement.style.setProperty('--ferris-image','url("data:image/webp;base64,/*FERRIS_WEBP*/")');
const $ = s => document.querySelector(s);
function escapeHtml(value) {
  return String(value ?? '').replace(/[&<>"']/g, c => ({
    '&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;'
  })[c]);
}
const h = escapeHtml;
const send = (action, data = {}) => window.ipc.postMessage(JSON.stringify({action, ...data}));

const paths = {
  design: 'M3 3h18v18H3zM3 9h18M10 9v12',
  modules: 'M12 2 2.8 7.1v10L12 22l9.2-4.9v-10zM3 7l9 5 9-5m-9 5v10M7.5 4.5l9 5',
  script: 'M7 6l-5 6 5 6m10-12 5 6-5 6M14 3l-4 18',
  project:'M3 6h9m4 0h5M3 18h4m4 0h10M12 4h4v4h-4zM7 16h4v4H7z',
  services:'M4 3h16v7H4zM4 14h16v7H4zM7 6.5h1m-1 11h1M12 6.5h5m-5 11h5',
  drivers:'M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3m-6 14v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3',
  json:'M8 3H6q-1 0-1 2v5l-2 2 2 2v5q0 2 1 2h2m8-18h2q1 0 1 2v5l2 2-2 2v5q0 2-1 2h-2',
  save:'M4 3h13l4 4v14H3V3zM8 3v7h8V3M7 21v-7h10v7',
  undo:'M3 5v6h6M4 11c4-9 17-6 17 4 0 2-1 4-2 5',
  redo:'M21 5v6h-6m5 0C16 2 3 5 3 15c0 2 1 4 2 5',
  new:'M13 3H4v18h16V10zM13 3v7h7M8 15h8m-4-4v8',
  open:'M2 18V5q0-1 1-1h6l3 3h7q1 0 1 1v2M2 19l3-8h17l-3 9H2z',
  plus:'M4 12h16M12 4v16',minus:'M4 12h16',close:'M5 5l14 14M19 5 5 19',
  play:'M6 3v18l14-9z', build:'M15 4 4 15l5 5L20 9M12 7l5 5m-8 3L4 20M5 19l-2 2M14 5l2-2 5 5-2 2',
  validate:'M12 2 3 6v5c0 6 4 9 9 11 5-2 9-5 9-11V6zM8 12l3 3 5-6',
  welcome:'M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2M2 9h20M6 6.5h.2M9 6.5h.2',
  license:'M5 3h10l4 4v14H5zM9 11h6m-6 4h6M14 3v5h5',
  components:'M3 3h7v7H3zm11 0h7v7h-7zM3 14h7v7H3zm11 0h7v7h-7z',
  directory:'M2 6q0-2 2-2h5l3 3h8q2 0 2 2v9q0 2-2 2H4q-2 0-2-2z',
  lock:'M7 10V7a5 5 0 0 1 10 0v3M6 10h12a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2M12 14v3',
  review:'M4 5l2 2 3-4M4 12l2 2 3-4m-5 9 2 2 3-4M13 5h7m-7 7h7m-7 7h7',
  install:'M12 2v13m-5-5 5 5 5-5M3 15v5h18v-5',
  finish:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M7.5 12l3 3 6-6',
  custom:'M4 7V4h16v3M12 4v16m-4 0h8',
  up:'m6 15 6-6 6 6',down:'m6 9 6 6 6-6',right:'m9 6 6 6-6 6', left:'m15 6-6 6 6 6',
  arrow:'M3 12h17m-7-7 7 7-7 7',
  trash:'M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7',
  copy:'M7 7h14v14H7zM3 16V3h13',
  check:'m4 12 5 5L20 6',
  fit:'M3 9V3h6m6 0h6v6m0 6v6h-6m-6 0H3v-6M7 8h10v8H7z',
  terminal:'M4 5l7 7-7 7m9 0h7', alert:'M12 3 2 21h20zM12 9v4m0 4v.1',
  screen:'M2 4h20v13H2zM12 17v4m-5 0h10',
  maximize:'M5 5h14v14H5z',
  restore:'M5 8h11v11H5zM8 8V5h11v11h-3',
  theme:'M12 2C7 2 2 6 2 12s5 10 10 10c5 0-1-7 4-7 3 0 6 0 6-4s-4-9-10-9ZM6 12h.5M9 7h.5m5.5 0h.5M18 11h.5',
  info:'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 11v5m0-9v.1',
  grip:'M9 5h.1M15 5h.1M9 12h.1M15 12h.1M9 19h.1M15 19h.1',
  refresh:'M4 11a8 8 0 1 1 1 5M4 5v6h6',
};
function icon(name, size=17) {
  return `<svg aria-hidden="true" class="i" width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linejoin="round" stroke-linecap="round" stroke-width="${name==='grip'?3:1.8}"><path d="${paths[name]}"/></svg>`;
}
function button(action, glyph, label='', title=label, cls='', disabled=false) {
  return `<button type="button" data-action="${h(action)}" class="${cls}${label?'':' square'}" title="${h(title)}" aria-label="${h(title)}" ${disabled?'disabled':''}>${glyph?icon(glyph):''}${h(label)}</button>`;
}

const kinds = {
  welcome:'시작', license:'사용권 계약', components:'구성 요소', directory:'설치 위치',
  review:'설치 확인', custom:'사용자 지정', install:'설치 진행', finish:'완료'
};
const sourceKinds = {local:'로컬 파일',download:'OTA 다운로드',build:'소스 빌드'};
// Only localize wizard chrome. The project author owns titles, copy, names and explicit button labels.
const wizardText = {
  ko: {
    ...kinds, ...sourceKinds,
    setup:'설치', destination:'설치 경로', items:'설치 항목', publisher:'게시자', sources:'다운로드 출처',
    fileHash:'파일 SHA-256', tlsServer:'서버 인증서 고정', tlsCa:'내장 CA만 신뢰',
    trusted:'Windows에서 신뢰하는 서명', untrusted:'Windows에서 신뢰하지 않는 서명', certificate:'인증서 확인',
    commands:'소스 빌드 명령 확인', permission:'소스 빌드 권한',
    allowBuild:'게시자와 소스를 확인했으며, 내 사용자 권한으로 빌드 명령을 실행하는 데 동의합니다.',
    accept:'사용권 계약에 동의합니다.', required:'필수', dependency:'의존성',
    readTerms:'약관을 끝까지 스크롤해 주세요.', termsRead:'약관을 모두 확인한 뒤 동의해 주세요.',
    termsAccepted:'동의하셨습니다. 다음으로 진행할 수 있습니다.',
    emptyTerms:'약관 본문이 비어 있습니다. 설치를 진행할 수 없습니다.',
    folder:'설치 폴더', browse:'찾아보기', choose:'폴더 선택',
    fixedFolder:'모든 사용자에게 설치할 때는 설치 폴더를 변경할 수 없습니다.',
    installing:'설치 중', failed:'설치 실패', complete:'설치 완료', preparing:'설치 파일을 준비하고 있습니다.',
    desktopShortcut:'바탕화면에 실행 아이콘 만들기',
    shortcutFailed:'설치는 완료했지만 바탕화면 아이콘을 설정하지 못했습니다.',
    skipShortcut:'바로가기 설정 건너뛰기',
    done:'마침', next:'다음', previous:'이전', close:'닫기', exit:'미리 보기 종료', cancel:'취소', retry:'다시 시도',
    noModules:'설치할 모듈을 선택하세요.', noLicense:'사용권 계약을 확인하고 동의하세요.',
    maintenance:'기존 설치를 찾았습니다', operation:'작업', installed:'현재 버전', packageVersion:'설치 파일',
    repair:'복구', reinstall:'재설치', update:'업데이트', rollback:'롤백',
    repairInfo:'빠진 파일과 설정만 채웁니다. 수정한 파일은 그대로 둡니다.',
    reinstallInfo:'설정을 유지하고 프로그램 파일을 제거한 뒤 다시 설치합니다.',
    updateInfo:'기존 설정을 유지하거나 새 버전에 맞게 변환한 뒤 업데이트합니다.',
    rollbackInfo:'현재 설정을 유지하고 프로그램 파일을 제거한 뒤 이전 버전을 설치합니다.',
    rollbackTitle:'이전 버전에서 설정이 호환되지 않을 수 있습니다',
    rollbackWarning:'마이그레이션 전의 설정은 복원할 수 없습니다. 진행하기 전에 현재 설정을 백업하세요.',
    acceptRollback:'설정 복원 제한을 이해했으며 롤백에 동의합니다.',
    fixedModules:'복구는 설치된 구성 요소만 대상으로 합니다. 구성을 바꾸려면 재설치를 선택하세요.',
    checking:'기존 설치를 확인하고 있습니다.', fresh:'새로 설치할 폴더입니다.', detectError:'기존 설치를 확인할 수 없습니다.',
    installedFolder:'기존 설치 폴더는 변경할 수 없습니다.',
    proceed:'계속', preview:'미리 보기입니다. 실제 설치 작업을 실행하지 않습니다.',
    ok:'확인', stop:'설치 중단', stopQuestion:'진행 중인 설치를 취소하시겠습니까?',
    error:'설치를 완료하지 못했습니다.'
  },
  en: {
    welcome:'Welcome', license:'License agreement', components:'Components', directory:'Installation folder',
    review:'Ready to install', custom:'Information', install:'Installing', finish:'Installation complete',
    local:'Local files', download:'OTA download', build:'Build from source',
    setup:'Install', destination:'Location', items:'Modules', publisher:'Publisher', sources:'Download sources',
    fileHash:'File SHA-256', tlsServer:'Pinned server certificate', tlsCa:'Embedded CAs only',
    trusted:'Signature trusted by Windows', untrusted:'Signature not trusted by Windows', certificate:'View certificate',
    commands:'Review source build commands', permission:'Permission to build from source',
    allowBuild:'I have checked the publisher and source code. I agree to run these build commands with my user permissions.',
    accept:'I accept the license agreement.', required:'Required', dependency:'Dependency',
    readTerms:'Scroll to the end of the agreement.', termsRead:'Review the terms before accepting.',
    termsAccepted:'Agreement accepted. You can continue.',
    emptyTerms:'The license text is empty. Installation cannot continue.',
    folder:'Installation folder', browse:'Browse', choose:'Choose a folder',
    fixedFolder:'The installation folder is fixed when installing for all users.',
    installing:'Installing', failed:'Installation failed', complete:'Installation complete', preparing:'Preparing installation files.',
    desktopShortcut:'Create a desktop shortcut',
    shortcutFailed:'Installation is complete. The desktop shortcut could not be set up.',
    skipShortcut:'Skip shortcut',
    done:'Finish', next:'Next', previous:'Back', close:'Close', exit:'Exit preview', cancel:'Cancel', retry:'Retry',
    noModules:'Select at least one module to install.', noLicense:'Read and accept the license agreement.',
    maintenance:'Existing installation found', operation:'Action', installed:'Installed', packageVersion:'Installer',
    repair:'Repair', reinstall:'Reinstall', update:'Update', rollback:'Roll back',
    repairInfo:'Restore missing files and settings. Keep modified files.',
    reinstallInfo:'Keep your settings, remove program files and install them again.',
    updateInfo:'Keep your settings or migrate them to the new version during the update.',
    rollbackInfo:'Keep your current settings, remove program files and install the older version.',
    rollbackTitle:'The older version may not read your settings',
    rollbackWarning:'Settings from before migration cannot be restored. Back up your current settings before you continue.',
    acceptRollback:'I understand this limitation and agree to roll back.',
    fixedModules:'Repair uses the installed components. Select Reinstall to change them.',
    checking:'Checking for an existing installation.', fresh:'A new installation will be created here.', detectError:'Could not check for an existing installation.',
    installedFolder:'The existing installation folder cannot be changed.',
    proceed:'Continue', preview:'Preview only. No changes will be made.',
    ok:'OK', stop:'Stop installation', stopQuestion:'Do you want to cancel the installation in progress?',
    error:'Could not complete the installation.'
  }
};
const language=()=>project.wizard_language==='en'?'en':'ko';
const t=key=>wizardText[language()][key];
const dialogText=key=>host.mode==='wizard'||preview?t(key):wizardText.ko[key];
const sourceIcons = {local:'directory',download:'install',build:'script'};
const layouts = {sidebar:'사이드바',top:'상단',minimal:'미니멀',poster:'포스터'};
const presets=/*THEME_PRESETS*/[];
const colorKeys=['accent','sidebar','background','foreground'];
const palette=Object.fromEntries(colorKeys.map(key=>[key,presets[0].theme[key]]));
const fonts = ['Malgun Gothic','Segoe UI','맑은 고딕','Gulim','Dotum','Arial','Verdana','Consolas','Noto Sans KR','Pretendard'];
const color = (value, fallback) => /^#[0-9a-f]{6}$/i.test(value) ? value : fallback;
function complement(hex) {
  const linear = hex.match(/[\da-f]{2}/ig).map(v => parseInt(v,16)/255)
    .map(v => v<=.04045 ? v/12.92 : ((v+.055)/1.055)**2.4);
  return linear[0]*.2126 + linear[1]*.7152 + linear[2]*.0722 > .18 ? '#071325' : '#FFFFFF';
}
function styleVars(input) {
  const theme = {...palette, ...input};
  const colors = Object.entries(palette).map(([k,d]) => `--${k}:${color(theme[k],d)};--on-${k}:${complement(color(theme[k],d))}`);
  const font = /^[\p{L}\p{N} _-]{1,64}$/u.test(theme.font) ? theme.font : 'Malgun Gothic';
  return `${colors.join(';')};--radius:${Math.min(Math.max(Number(theme.radius)||0,0),40)}px;--family:'${font}'`;
}
function brandLogo() {
  return `/*STUDIO_MARK*/`;
}
function ferris() {
  return `<div class="ferris" aria-hidden="true">
    <span class="rays"></span><span class="courier"></span>
    <svg viewBox="0 0 280 430" fill="currentColor">
      <path d="M20 111q2 11 10 12-8 1-10 12-1-11-10-12 9-1 10-12M254 36q2 14 12 16-10 2-12 16-2-14-12-16 10-2 12-16M44 12q1 8 8 9-7 1-8 9-1-8-8-9 7-1 8-9"/>
      <circle cx="271" cy="74" r="2.5"/><circle cx="25" cy="35" r="2.5"/>
    </svg>
  </div>`;
}
function artwork() {
  return `<svg class="art" viewBox="0 0 300 310" aria-hidden="true">
    <defs>
      <linearGradient id="top" x1="0" y1="0" x2="1" y2="1">
        <stop stop-color="#fff"/><stop offset="1" stop-color="var(--accent)"/>
      </linearGradient>
      <linearGradient id="front" x1="0" y1="0" x2="1" y2="1">
        <stop stop-color="#fff" stop-opacity=".8"/><stop offset="1" stop-color="#fff" stop-opacity=".08"/>
      </linearGradient>
      <pattern id="lattice" width="76" height="42" patternUnits="userSpaceOnUse">
        <path d="M0 0 76 42M0 42 76 0" fill="none" stroke="currentColor" stroke-width=".6" opacity=".34"/>
      </pattern>
    </defs>
    <path fill="url(#lattice)" d="M0 89h300v222H0z"/>
    <g fill="var(--accent)" stroke="#fff" stroke-opacity=".65" stroke-linejoin="round">
      <path d="M48 191l102-57 102 57v12l-102 57-102-57z" opacity=".5"/>
      <path d="M48 191l102 57 102-57-102-57z"/>
      <path d="M48 191l102 57v12L48 203z" fill="url(#front)"/>
      <path d="M65 168l85-47 85 47v11l-85 47-85-47z"/>
      <path d="M65 168l85-47 85 47-85 47z" fill="url(#top)"/>
      <path d="M65 168l85 47v11l-85-47z" fill="url(#front)"/>
      <path d="M86 81l64-36 64 36v70l-64 36-64-36z"/>
      <path d="M86 81l64-36 64 36-64 36z" fill="url(#top)"/>
      <path d="M86 81l64 36v70l-64-36z" fill="url(#front)"/>
      <path d="M214 81l-64 36v70l64-36z" fill="#fff" opacity=".08"/>
      <path d="M109 68l64 36v24l18-10V94l-64-36z" fill="white" opacity=".87" stroke="none"/>
      <path d="M100 134l24 13m-24-6 14 8" fill="none" stroke-width="3"/>
    </g>
    <path d="M48 174V80l102-57 102 57v94M150 268v28" stroke="currentColor" fill="none" stroke-dasharray="4 5" opacity=".45"/>
    <g fill="currentColor"><circle cx="48" cy="80" r="3"/><circle cx="252" cy="80" r="3"/><circle cx="150" cy="23" r="3"/><circle cx="150" cy="296" r="3"/></g>
  </svg>`;
}

let project, script, host, busy = '', picker = '', tab = 'design', page = 0, item = 0;
let wiz, preview = false, zoom = 0, history = [], position = 0, saved = '', lastEdit = '', lastTime = 0;
let output = [], outputOpen = false, menuOpen = false;
// This is a Studio session preference. The manifest keeps its single default format.
let buildBoth = true;

function resetWizard() {
  clearTimeout(wiz?.timer);
  let path = host.directory || project.app.install_dir;
  if (host.mode==='studio') {
    const base=host.base && host.machine===isMachine()?host.base:installBase()+'\\';
    path=base+project.app.install_dir.replaceAll('/','\\');
  }
  wiz = { step:0, directory:path, probe:null, checking:null,
    percent:0, events:[], error:'', done:false, running:false, desktopShortcut:null, finishing:false };
  setDetection(host.mode==='wizard'?host.detection:null);
}
function setDetection(data) {
  wiz.detection=data?.installed_version ? data : null;
  const mode=wiz.detection?.choices.includes(host.requested_mode)?host.requested_mode:wiz.detection?.action;
  chooseMode(mode || 'install');
}
function chooseMode(mode) {
  wiz.mode=mode;
  wiz.acceptLicense=wiz.acceptRollback=wiz.allowBuild=false;
  wiz.licenseRead=false;
  wiz.licenseDirectory=null;
  // Rebuild the runtime sequence on each choice, leaving authored steps intact.
  // Restoring missing files does not introduce new license terms.
  const steps=mode==='repair'?project.steps.filter(s=>s.kind!=='license'):project.steps;
  wiz.steps=wiz.detection ? [{kind:'maintenance',title:t('maintenance')},...steps] : steps;
  const installed=wiz.detection?.modules;
  const ids=mode==='repair' ? installed : host.requested_modules ?? host.modules ?? installed;
  wiz.selection=new Set(project.modules.filter(m=>m.required || (ids ? ids.includes(m.id) : m.selected)).map(m=>m.id));
}
function operationLabel(detection=wiz.detection, mode=wiz.mode) {
  return `${t(mode)} · ${detection.installed_version} → ${project.app.version}`;
}
function rollbackNotice() {
  return `<div class="rollback-warning" role="alert">${icon('alert',21)}
    <div><strong>${t('rollbackTitle')}</strong><div>${t('rollbackWarning')}</div></div>
  </div>`;
}
function maintenance() {
  const {choices,installed_version}=wiz.detection;
  return `<div class="detected">
    <b>${t('installed')} ${h(installed_version)}</b>${icon('arrow')}<b>${t('packageVersion')} ${h(project.app.version)}</b>
    <span title="${t('installedFolder')}">${icon('lock',14)}${h(wiz.directory)}</span>
  </div>
  <div class="mode-options" role="radiogroup" aria-label="${t('operation')}">
    ${choices.map(mode=>`<label>
      <input type="radio" data-action="mode" name="mode" value="${h(mode)}" ${wiz.mode===mode?'checked':''}>
      <span><strong>${t(mode)}</strong><small>${t(mode+'Info')}</small></span>
    </label>`).join('')}
  </div>
  ${wiz.mode==='rollback'?rollbackNotice()+check('agree-rollback',t('acceptRollback'),wiz.acceptRollback):''}`;
}
const fixedDirectory=()=>isMachine() || !!wiz.detection;
const canEditDirectory=()=>!fixedDirectory() && !wiz.probe?.locking && wiz.steps[wiz.step]?.kind==='directory';
function selectedIds() {
  const result = new Set(wiz.selection);
  const byId = new Map(project.modules.map(m => [m.id,m]));
  for (const id of result) for (const dep of byId.get(id)?.depends ?? []) result.add(dep);
  return result;
}
function selection() {
  const ids = selectedIds();
  return project.modules.filter(m=>ids.has(m.id));
}
// Studio can infer a target from the manifest. The live wizard uses only
// the host's offer after it has verified which files were actually installed.
function previewShortcut() {
  const key=path=>path.replaceAll('\\','/').toLowerCase();
  const exe=path=>/\.exe$/i.test(path);
  const targets=modules=>modules.map(m=>m.target).filter(exe).map(key);
  const active=new Set(targets(selection()));
  const excluded=new Set([...project.settings.files,...(project.services??[]).map(s=>s.path)].map(key));
  for(const path of targets(project.modules)) if(!active.has(path)) excluded.add(path);
  const eligible=path=>exe(path) && !excluded.has(key(path));
  const links=project.shortcuts.filter(s=>exe(s.path));
  const desktop=links.filter(s=>s.location==='desktop');
  const link=(desktop.length?desktop:links).find(s=>eligible(s.path));
  if(link) return {name:link.name,checked:true};
  if(desktop.length) return null;
  const fallback=project.autoupdate.executable;
  if(eligible(fallback) || (!links.length && !fallback && [...active].filter(eligible).length===1))
    return {name:project.app.name,checked:true};
  return null;
}
function needsBuildConsent(modules=selection()) {
  // Older hosts cannot rule out a build. Only an explicit negative skips consent.
  if(wiz.mode==='repair' && wiz.detection?.repair_build_required===false) return false;
  return modules.some(m=>m.kind==='build');
}
function insertVariables(value) {
  return String(value ?? '').replace(/\{(name|version|publisher|description|directory)\}/g,
    (_, key) => key==='directory' ? wiz.directory : project.app[key] ?? '');
}
function check(action,label,checked,disabled=false) {
  return `<label class="checkbox"><input type="checkbox" data-action="${h(action)}" ${checked?'checked':''} ${disabled?'disabled':''}><span>${label}</span></label>`;
}
function tlsFingerprints(tls) {
  return `<div class="tls-fingerprints">${tls.certificates.map(cert=>`<code>${h(cert.sha256)}</code>`).join('')}</div>`;
}
function sourceDetails(m) {
  return `<div class="build-details"><b>${h(m.name)}</b> · ${h(m.url)}
    <pre>${t('fileHash')}  ${h(m.sha256)}</pre>
    ${m.tls?`<div class="tls-review">HTTPS · ${t(m.tls.mode==='ca'?'tlsCa':'tlsServer')} · SHA-256
      ${tlsFingerprints(m.tls)}</div>`:''}
    ${m.kind==='build'?`<pre>${h(m.commands.map(cmd=>JSON.stringify(cmd)).join('\n'))}</pre>`:''}</div>`;
}
function review() {
  const modules = selection();
  const downloads = modules.filter(m=>m.kind==='download');
  return `<dl class="review">
    <dt>${t('destination')}</dt><dd>${h(wiz.directory)}</dd>
    ${wiz.detection?`<dt>${t('operation')}</dt><dd class="operation"><strong>${h(operationLabel())}</strong>
      ${wiz.mode==='rollback'?`<span title="${t('rollbackTitle')}">${icon('alert',16)}</span>`:''}</dd>`:''}
    <dt>${t('items')}</dt><dd>${modules.map(m => h(m.name)).join(', ') || '—'}</dd>
    <dt>${t('publisher')}</dt><dd>${h(project.app.publisher)}</dd>
  </dl>
  ${certificate()}
  ${downloads.length?`<details><summary>${t('sources')} (${downloads.length})</summary>
    ${downloads.map(sourceDetails).join('')}</details>`:''}
  ${needsBuildConsent(modules) ? buildConsent() : ''}`;
}
function certificate() {
  return !host.certificate?'':`<details>
    <summary>${t(host.trusted?'trusted':'untrusted')} · ${t('certificate')}</summary>
    <code>SHA-256  ${h(host.certificate)}</code></details>`;
}
function buildConsent() {
  const commands = selection().filter(m => m.kind==='build').map(sourceDetails).join('');
  return `<div class="permission">
    <details><summary>${t('commands')}</summary>${commands}</details>
    ${check('agree-build',t('allowBuild'),wiz.allowBuild)}
  </div>`;
}
function wizardContents(step) {
  switch (step.kind) {
    case 'maintenance': return maintenance();
    case 'license': return `<div class="license-text" role="region" aria-label="${t('license')}" tabindex="0"
      aria-describedby="license-status">${h(insertVariables(step.body))}</div>
      <div class="license-status" id="license-status" role="status">${icon('down',15)}${t('readTerms')}</div>
      ${check('agree-license',t('accept'),wiz.acceptLicense,!wiz.licenseRead)}`;
    case 'components': {
      const ids = selectedIds();
      const deps = new Set(selection().flatMap(m => m.depends));
      return `${wiz.mode==='repair'?`<p>${t('fixedModules')}</p>`:''}<div class="module-options">${project.modules.map((m,i) =>
        check('module:'+i, `<strong>${h(m.name)}</strong>
          <small>${m.required?t('required')+' · ':deps.has(m.id)?t('dependency')+' · ':''}${t(m.kind)}${m.description?'  |  '+h(m.description):''}</small>`,
          ids.has(m.id),wiz.mode==='repair'||m.required||deps.has(m.id))).join('')}</div>`;
    }
    case 'directory':return `<label class="field-name" for="location">${t('folder')}</label>
      <div class="location"><input id="location" value="${h(wiz.directory)}" spellcheck="false" aria-describedby="detection" ${fixedDirectory()?'readonly':''}>
      ${fixedDirectory()?'':button('browse','open',t('browse'),t('choose'),'secondary',preview)}</div>
      <div id="detection" aria-live="polite">${fixedDirectory()?icon('lock',15)+t(isMachine()?'fixedFolder':'installedFolder'):''}</div>`;
    case 'review': return review();
    case 'install': return `<div id="progress">${renderProgress()}</div>`;
    case 'welcome':return `<div class="publisher">${appIcon(22)}
      <div><strong>${h(project.app.name)}</strong><span>${h(project.app.publisher)} · v${h(project.app.version)}</span></div></div>`;
    default:return '';
  }
}
function renderProgress() {
  const sample = host.mode==='studio' && !preview;
  const pct = sample ? 42 : wiz.percent;
  return `<div class="meter-caption"><span>${t(wiz.error?'failed':wiz.done?'complete':'installing')}</span><b>${pct}%</b></div>
    <div class="meter" role="progressbar" aria-valuenow="${pct}" aria-valuemin="0" aria-valuemax="100"><i style="width:${pct}%"></i></div>
    <pre class="events" aria-live="polite">${h(sample?t('preparing'):wiz.events.slice(-20).join('\n'))}</pre>`;
}
function appIcon(size) {
  return host.icon_preview ? `<span class="app-icon" style="width:${size}px;height:${size}px" aria-hidden="true"></span>` : icon('modules',size);
}
function maximizeControl() {
  const en=language()==='en';
  return host.mode==='wizard' && host.maximized
    ? ['restore',en?'Restore':'이전 크기로 복원'] : ['maximize',en?'Maximize':'최대화'];
}
function windowControls() {
  const en=language()==='en';
  const inPreview=host.mode==='studio';
  const [glyph,label]=maximizeControl();
  const grip=project.theme.resizable?`<span class="resize-grip" aria-hidden="true"
    title="${en?'Drag to resize':'드래그하여 창 크기 조절'}" ${!inPreview && host.maximized?'hidden':''}>
    <svg width="26" height="26" viewBox="0 0 26 26" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
      <path d="M6 21 21 6M12 21 21 12M18 21 21 18"/>
    </svg>
  </span>`:'';
  return `<div class="window-tools">
    <div class="drag-region" aria-hidden="true"></div>
    <div class="window-actions" role="group" aria-label="${en?'Window controls':'창 제어'}">
      ${button('window-minimize','minus','',en?'Minimize':'최소화','',inPreview)}
      ${project.theme.resizable?button('window-maximize',glyph,'',label,'',inPreview):''}
      ${button('window-close','close','',en?'Close':'닫기','',wiz.finishing)}
    </div>
  </div>${grip}`;
}
function wizard(index) {
  const {theme} = project;
  const {steps} = wiz;
  const step = steps[index];
  if (!step) return '<p class="empty">왼쪽에서 설치 단계를 추가하세요.</p>';
  // The stock folder prompt asks for a choice. Keep custom copy intact on fixed paths.
  const fixed=fixedDirectory() && step.kind==='directory';
  const fixedTitle=fixed && ['설치 위치 선택','Choose installation folder'].includes(step.title);
  const fixedBody=fixed && ['{name}을 설치할 폴더를 선택하세요.','Select a destination for {name}.'].includes(step.body);
  const last = index === steps.length-1;
  const finish = step.kind==='finish' || wiz.done;
  const shortcut = finish && (host.mode==='studio' && !preview ? previewShortcut() : wiz.desktopShortcut);
  const shortcutFailed=shortcut && wiz.error;
  const installing = step.kind==='install';
  const layout = Object.hasOwn(layouts,theme.layout) ? theme.layout : 'sidebar';
  const poster=layout==='poster';
  const backdrop=theme.backdrop==='ferris'||(theme.backdrop==='image' && host.background_preview);
  const art=poster||backdrop?'none':step.kind==='welcome' ? (theme.welcome_art??'package') : 'package';
  const guide=art==='ferris';
  const rustPalette=theme.accent.toUpperCase()===palette.accent && theme.sidebar.toUpperCase()===palette.sidebar;
  const committing=steps[index+1]?.kind==='install';
  const next = shortcutFailed ? t('retry') : committing && wiz.detection ? t(wiz.mode)
    : step.next || t(finish?'done':committing?'setup':last?'close':'next');
  const disabled = wiz.finishing || (step.kind==='license' && !wiz.acceptLicense)
    || (step.kind==='maintenance' && wiz.mode==='rollback' && !wiz.acceptRollback)
    || (step.kind==='components' && !selection().length) || (step.kind==='directory' && !wiz.directory.trim())
    || (step.kind==='review' && !wiz.allowBuild && needsBuildConsent());
  const label = t(step.kind);
  const classes=['wizard',layout,guide&&'with-ferris',rustPalette&&'rust-palette',
    theme.chromeless&&'chromeless',backdrop&&'has-backdrop',
    poster&&theme.content_position==='left'&&'content-left'].filter(Boolean).join(' ');
  const pos=['left','right','center'].includes(theme.image_position)?theme.image_position:'auto';
  const bg=backdrop?`<div aria-hidden="true" class="backdrop ${theme.backdrop==='ferris'?'builtin':'custom'} ${theme.image_fit==='cover'?'cover':'contain'} pos-${pos}"></div>`:'';
  return `<article lang="${language()}" class="${classes}" style="${h(styleVars(theme))}">
    ${bg}
    ${theme.chromeless?windowControls():''}
    <aside>
      <div class="product">${appIcon(24)}<b>${h(project.app.name)}</b></div>
      ${layout==='sidebar' && art!=='none' ? (guide?ferris():artwork()):''}
      <span class="version">v${h(project.app.version)}</span>
    </aside>
    <div class="wizard-main">
      <header>
        ${poster?`<b class="poster-brand">${appIcon(19)}<span>${h(project.app.name)}</span></b>`:''}
        <span>${String(index+1).padStart(2,'0')} / ${String(steps.length).padStart(2,'0')}</span>
        <div>${steps.map((_,i)=>`<i class="${i<=index?'passed':''}"></i>`).join('')}</div>
      </header>
      <section${step.kind==='license'?' class="license-page"':''}>
        <div>
          ${finish?`<div class="success">${icon('finish',42)}</div>`:''}
          <h1>${h(fixedTitle?label:insertVariables(step.title)||label)}</h1>
          ${!fixedBody&&step.kind!=='license'&&step.body?`<p>${h(insertVariables(step.body))}</p>`:''}
          ${wizardContents(step)}
          ${wiz.error?`<div class="wizard-error" role="alert">${h(wiz.error)}</div>`:''}
          ${shortcutFailed?button('skip-shortcut','',t('skipShortcut'),t('skipShortcut'),'secondary'):''}
        </div>
        ${guide && layout!=='sidebar'?ferris():''}
      </section>
      <footer>
        ${!finish ? button('cancel','',t(preview?'exit':'cancel')) : ''}
        ${shortcut?check('desktop-shortcut',`<span title="${h(shortcut.name)}">${t('desktopShortcut')}</span>`,shortcut.checked!==false,wiz.finishing):''}
        <div class="spacer"></div>
        ${!finish && index>0 && (!installing || wiz.error) ? button('previous','left',t('previous')) : ''}
        ${installing && wiz.error?button('retry','refresh',t('retry'),t('retry'),'primary'):
          !installing || finish?`<button data-action="next" class="primary" ${disabled?'disabled':''}>${h(insertVariables(next))}${finish?'':icon('arrow')}</button>`:''}
      </footer>
    </div>
  </article>`;
}
// Measure the rendered text, including wrapped lines, at the current window size.
// A short agreement already in full view needs no artificial scrolling.
const licenseObserver=new ResizeObserver(checkLicenseEnd);
function checkLicenseEnd() {
  const text=$('.license-text');
  if(!text || !text.clientHeight) return;
  const editing=!!text.closest('#canvas-view');
  if(!editing && wiz.licenseRead) return;
  const empty=!text.textContent.trim();
  const reached=!empty && text.scrollHeight-text.scrollTop-text.clientHeight<=1;
  if(reached && !editing) {
    wiz.licenseRead=true;
    wiz.licenseDirectory=wiz.directory;
  }
  const status=$('#license-status');
  const key=empty?'emptyTerms':reached?'termsRead':'readTerms';
  if(status.dataset.state!==key) {
    status.dataset.state=key;
    status.innerHTML=icon(empty?'alert':reached?'check':'down',15)+t(key);
    $('[data-action=agree-license]').disabled=!reached;
  }
}
function observeLicense() {
  licenseObserver.disconnect();
  const text=$('.license-text');
  if(!text) return;
  if(wiz.licenseRead) {
    $('#license-status').innerHTML=icon('check',15)+t(wiz.acceptLicense?'termsAccepted':'termsRead');
    return;
  }
  text.addEventListener('scroll',checkLicenseEnd,{passive:true});
  licenseObserver.observe(text);
  checkLicenseEnd();
}
function refreshWizard() {
  const el = $('#wizard');
  if (el) {
    el.innerHTML = wizard(wiz.step);
    observeLicense();
  }
}
function goTo(index) {
  wiz.step=index;
  wiz.error='';
  refreshWizard();
}

// Probe edited destinations without replacing the focused input. The host sends
// no request ID on errors, so only one probe can be in flight at a time.
function probeDirectory(directory,immediate=false) {
  if(!canEditDirectory()) return;
  clearTimeout(wiz.timer);
  if(preview) {
    wiz.directory=directory;
    $('[data-action=next]').disabled=!directory.trim();
    return;
  }
  wiz.probe={directory};
  showDetection();
  if(immediate) requestDetection();
  else wiz.timer=setTimeout(requestDetection,300);
}
function requestDetection() {
  clearTimeout(wiz.timer);
  if(!canEditDirectory() || wiz.checking || !wiz.probe?.directory.trim() || wiz.probe.result) return;
  wiz.checking=wiz.probe;
  send('detect',{directory:wiz.checking.directory});
}
function showDetection() {
  const {directory,result,error,locking=false}=wiz.probe;
  const status=$('#detection');
  status.innerHTML=error?`<div class="wizard-error" role="alert">${h(error)}</div>`+button('detect','refresh',t('retry'))
    : !directory.trim()?'': !result?t('checking'): result.installed_version?h(operationLabel(result,result.action)):t('fresh');
  $('[data-action=next]').disabled=!result;
  $('#location').readOnly=locking;
  $('[data-action=browse]').disabled=locking;
  const previous=$('[data-action=previous]');
  if(previous) previous.disabled=locking;
}
function detectionResult(data) {
  const request=wiz.checking;
  wiz.checking=null;
  if(!canEditDirectory() || !request || !wiz.probe) return;
  if(request!==wiz.probe) return requestDetection();
  if(data.ok && data.data?.directory===request.directory) {
    wiz.probe.result=data.data;
  } else wiz.probe.error=data.message||t('detectError');
  showDetection();
}
function applyDirectory() {
  const result=wiz.probe.result;
  // A typed path can transiently match an installation. Only confirm the
  // destination with the host once the user advances past the folder page.
  if(result.installed_version) {
    wiz.probe={directory:result.directory,locking:true};
    showDetection();
    send('lock-directory',{directory:result.directory});
    return true;
  }
  wiz.probe=null;
  wiz.directory=result.directory;
  wiz.allowBuild=false;
  return false;
}
function lockedDirectory(data) {
  if(!wiz.probe?.locking) return;
  if(!data.ok || !data.data?.installed_version || !data.data.directory) {
    wiz.probe={directory:wiz.probe.directory,error:data.message||t('detectError')};
    return showDetection();
  }
  wiz.probe=null;
  wiz.directory=data.data.directory;
  setDetection(data.data);
  goTo(0);
}
function termsChanged() {
  const index=wiz.steps.findIndex(step=>step.kind==='license');
  if(index<0 || !wiz.licenseRead || wiz.licenseDirectory===wiz.directory) return false;
  const step=wiz.steps[index];
  if(![step.title,step.body].some(text=>text?.includes('{directory}'))) return false;
  wiz.licenseRead=wiz.acceptLicense=false;
  goTo(index);
  return true;
}
function startInstall() {
  if (wiz.running || wiz.probe) return;
  if (wiz.mode==='rollback'&&!wiz.acceptRollback) return goTo(0);
  if (!selection().length) return notice(t('noModules'));
  if (termsChanged()) return;
  if (wiz.steps.some(s=>s.kind==='license')&&(!wiz.licenseRead||!wiz.acceptLicense)) return notice(t('noLicense'));
  if (needsBuildConsent()&&!wiz.allowBuild) {
    const approval=ask(t('permission'),certificate()+buildConsent(),t('proceed'),()=>{
      wiz.allowBuild=true;
      startInstall();
    });
    if(approval) approval.querySelector('[value=ok]').disabled=true;
    return;
  }
  wiz.running=true;
  wiz.percent=0;
  wiz.events=[];
  goTo(wiz.steps.findIndex(s=>s.kind==='install'));
  if (preview) {
    wiz.events=[t('preview')];
    wiz.percent=100;
    refreshWizard();
    const simulation=wiz;
    setTimeout(()=>{ if(preview && wiz===simulation && wiz.running) finishInstall(previewShortcut()); },950);
  } else {
    send('install',{directory:wiz.directory, modules:[...selectedIds()],
      acceptLicense:wiz.acceptLicense,allowBuild:wiz.allowBuild,mode:wiz.mode,accept_rollback:wiz.acceptRollback});
  }
}
function finishInstall(shortcut) {
  wiz.running=false;
  wiz.done=true;
  wiz.desktopShortcut=shortcut;
  wiz.percent=100;
  goTo(Math.min(wiz.step+1,wiz.steps.length-1));
}
function wizardAction(key, arg, el) {
  switch(key) {
    case 'skip-shortcut':
    case 'window-close':return closeWindow();
    case 'window-minimize':case 'window-maximize':
      if(host.mode==='wizard' && project.theme.chromeless && (key==='window-minimize'||project.theme.resizable)) send(key);
      return;
    case 'mode':
      if(!wiz.detection?.choices.includes(el.value)) return;
      chooseMode(el.value);
      refreshWizard();
      $('input[name=mode]:checked').focus({preventScroll:true});
      break;
    case 'agree-rollback':
      wiz.acceptRollback=el.checked;
      $('[data-action=next]').disabled=!wiz.acceptRollback;
      break;
    case 'agree-build':
      if($('#prompt')) $('#prompt [value=ok]').disabled=!el.checked;
      else {
        wiz.allowBuild=el.checked;
        $('[data-action=next]').disabled=!wiz.allowBuild;
      }
      break;
    case 'agree-license':
      if(!wiz.licenseRead || el.disabled) return;
      wiz.acceptLicense=el.checked;
      $('#license-status').innerHTML=icon('check',15)+t(wiz.acceptLicense?'termsAccepted':'termsRead');
      $('[data-action=next]').disabled=!el.checked;
      break;
    case 'desktop-shortcut':
      if(wiz.done && wiz.desktopShortcut && !wiz.finishing) wiz.desktopShortcut.checked=el.checked;
      break;
    case 'module': {
      if(wiz.mode==='repair') return;
      const id=project.modules[arg].id;
      if (el.checked) wiz.selection.add(id);
      else wiz.selection.delete(id);
      wiz.allowBuild=false;
      const scroll=$('.wizard section').scrollTop;
      refreshWizard();
      $('.wizard section').scrollTop=scroll;
      break;
    }
    case 'browse': if (!preview && canEditDirectory()) send('browse'); break;
    case 'detect': if(wiz.probe) probeDirectory(wiz.probe.directory,true); break;
    case 'next': {
      if(wiz.steps[wiz.step].kind==='license' && (!wiz.licenseRead||!wiz.acceptLicense)) return;
      if(wiz.probe && (!wiz.probe.result || applyDirectory())) return;
      if(termsChanged()) return;
      const next=wiz.steps[wiz.step+1];
      if (!next || wiz.done) closeWindow(true);
      else if (next.kind==='install') startInstall();
      else goTo(wiz.step+1);
      break;
    }
    case 'retry': startInstall(); break;
    case 'previous':
      if(wiz.probe?.locking) return;
      clearTimeout(wiz.timer);
      wiz.probe=null;
      if(termsChanged()) return;
      goTo(wiz.step-1);
      break;
    case 'cancel': closeWindow(); break;
  }
}

// Studio edits the same manifest as the CLI, preserving unedited fields.
const tabs={design:'디자인',modules:'모듈',script:'스크립트',project:'프로젝트',json:'JSON'};
const isMsi=()=>project.package_format==='msi';
const includesMsi=()=>buildBoth || isMsi();
const buildFormats=()=>buildBoth?'EXE + MSI':isMsi()?'MSI':'EXE';
const isMachine=()=>project.scope==='machine';
const skipsScript=()=>isMachine() || (includesMsi() && project.msi_ignore_script);
const installBase=()=>isMachine()?'%ProgramFiles%':'%LOCALAPPDATA%\\Programs';
function presetName(style) {
  return presets.find(({theme})=>colorKeys.every(key=>theme[key]===style[key]?.toUpperCase()))?.name??'사용자 지정';
}
function studioThemeButton() {
  const mint=host.studio_theme==='mint';
  return button('studio-theme','theme','',mint?'Studio 테마 · 페리스로 전환':'Studio 테마 · 민트로 전환','studio-switch');
}
function topbar() {
  return `<header class="topbar">
    <div class="logo">${brandLogo()}<strong>RS Installer</strong><span>STUDIO</span></div>
    <div class="divider"></div>
    ${button('new','new','','새 프로젝트')+button('open','open','','프로젝트 열기 (Ctrl+O)')}
    <span class="file" title="${h(host.root)}">${h(project.app.name)}</span><span id="dirty"></span>
    <div class="spacer"></div>
    ${studioThemeButton()}
    <div class="divider"></div>
    ${button('undo','undo','','실행 취소 (Ctrl+Z)')+button('redo','redo','','다시 실행 (Ctrl+Shift+Z)')}
    <div class="divider"></div>
    ${button('save','save','저장','프로젝트 저장 (Ctrl+S)')}
    ${button('validate','validate','검증','프로젝트 및 스크립트 검증 (F7)')}
    ${button('preview','play','미리 보기','설치 흐름 테스트 (F5)','outline')}
    ${button('build','modules',buildFormats()+' 빌드','저장 후 서명된 설치 파일 만들기 (Ctrl+B)','primary')}
  </header>`;
}
function rail() {
  return `<nav class="rail">${Object.entries(tabs).map(([id,label]) =>
    `<button data-action="tab:${id}" class="${id===tab?'active':''}">${icon(id,21)}${label}</button>`).join('')}</nav>`;
}
function status() {
  return `<footer class="status">
    <span id="state"></span><span class="path" title="${h(host.root)}">${h(host.root)}</span>
    <div class="spacer"></div>${icon('modules',14)} ${buildFormats()} · ${isMachine()?'모든 사용자':'현재 사용자'} · ${project.modules.length}개 모듈
    <button data-action="log">${icon('terminal',15)} 출력 ${icon(outputOpen?'down':'up',14)}</button>
  </footer>`;
}
function logPanel() {
  return `<div class="log-panel" ${!outputOpen?'hidden':''}>
    <div class="row">${icon('terminal')} 출력<div class="spacer"></div>${button('clear','trash','','출력 지우기')+button('log','close','','닫기')}</div>
    <div id="logs"></div></div>`;
}
function sideHeader(title,action,desc) {
  return `<div class="heading"><strong>${h(title)}</strong><div class="spacer"></div>
    ${button(action,'plus','',desc,'add')}</div>`;
}
function fixedTail() {
  const steps=project.steps;
  return tab==='design' && steps.at(-2)?.kind==='install' && steps.at(-1)?.kind==='finish';
}
function navigatorPanel() {
  const modules=tab==='modules', rows = modules ? project.modules : project.steps;
  const index=modules?item:page, last=rows.length-(fixedTail()?3:1), locked=index>last;
  const pinned=!modules && rows[index]?.kind==='license';
  const canAddLicense=!modules && !rows.some(s=>s.kind==='license');
  return `<div class="navigator">
    ${modules ? sideHeader('설치 모듈','add-module','새 모듈 추가') : sideHeader('설치 단계','menu','설치 단계 추가')}
    ${menuOpen?`<div class="menu">${Object.entries(kinds).filter(([k])=>k==='license'?canAddLicense:k==='custom'||!rows.some(s=>s.kind===k))
        .map(([k,v])=>button('add-step:'+k,k,k==='license'?'사용권 계약 (EULA)':v)).join('')}</div>`:''}
    <div class="nav-list">
      ${rows.map((row,i)=>{
        const current=i===(modules?item:page), kind=row.kind;
        const name=modules?row.name:kinds[kind], desc=modules?sourceKinds[kind]:insertVariables(row.title);
        return `<button data-action="choose:${i}" data-index="${i}" draggable="${i<=last && kind!=='license'}" class="nav-item ${current?'selected':''}" title="${h(desc)}">
          <span class="thumb">${icon(modules?sourceIcons[kind]:kind,18)}</span>
          <span><strong>${h(name)}</strong><small>${h(desc||'제목 없음')}</small></span>
          <span class="number">${String(i+1).padStart(2,'0')}</span>${icon('grip',15)}
        </button>`;
      }).join('')}
    </div>
    ${canAddLicense?button('enable-eula','license','사용권 계약 추가','기본 약관으로 EULA 단계 추가','add-eula'):''}
    <div class="actions">
      ${button('up','up','','위로 이동','',locked||pinned||!index)}
      ${button('down','down','','아래로 이동','',pinned||index>=last)}
      <div class="spacer"></div>
      ${button('remove','trash','','선택 항목 삭제','danger',locked||last===0)}
    </div>
  </div>`;
}
function previewFrame(index,id) {
  const chrome=project.theme.chromeless;
  return `<div class="preview-frame${chrome?' borderless':''}">
    ${chrome?'':`<div class="window-caption">${appIcon(16)}
      <span>${h(project.app.name)} ${language()==='en'?'Setup':'설치'}</span><div class="spacer"></div>
      <div class="caption-actions${project.theme.resizable?'':' fixed'}" aria-hidden="true">${icon('minus',14)}${icon('maximize',14)}${icon('close',14)}</div></div>`}
    <div id="${id}" ${id==='canvas-view'?'inert':''}>${wizard(index)}</div>
  </div>`;
}
function canvas() {
  return `<section class="canvas">
    <div class="canvas-label">${icon('screen',16)}<span>설치 화면</span>${icon('right',13)}<b>${h(kinds[project.steps[page]?.kind])}</b>
      <div class="spacer"></div><span class="size">820 × 540</span>
    </div>
    <div id="stage">${previewFrame(page,'canvas-view')}</div>
    <div class="scale">
      ${button('smaller','minus','','축소')}<span id="zoom"></span>${button('larger','plus','','확대')}
      <div class="divider"></div>${button('fit','fit','','화면에 맞추기')}
    </div>
  </section>`;
}
function ref(path) {
  const parts=path.split('.'), key=parts.pop();
  return [parts.reduce((o,k)=>o[k],project),key];
}
function field(path,label,type='text',hint='',choices={},disabled=false) {
  const [obj,k]=ref(path), val=obj[k]??'';
  const attr=`data-bind="${path}" aria-label="${h(label)}" ${disabled?'disabled':''}`;
  if(type==='bool') return `<label class="checkbox"><input type="checkbox" ${attr} ${val?'checked':''}><span>${h(label)}</span></label>`;
  let input;
  if(type==='select') input=`<select ${attr}>${Object.entries(choices).map(([key,label])=>
    `<option value="${h(key)}" ${key===val?'selected':''}>${h(label)}</option>`).join('')}</select>`;
  else if(type==='area') input=`<textarea ${attr} rows="4" placeholder="${h(hint)}">\n${h(val)}</textarea>`;
  else if(type==='paths'||type==='args') input=`<textarea ${attr} data-lines="${type}" rows="${type==='args'?4:3}" placeholder="${h(hint)}" spellcheck="false">\n${h(val.join('\n'))}</textarea>`;
  else if(type==='number') input=`<input ${attr} type="number" min="${choices.min??0}"
    ${choices.max!=null?`max="${choices.max}"`:''} ${choices.required?'required':''} value="${h(val)}">`;
  else if(type==='color') input=`<span class="swatch"><input type="color" ${attr} value="${color(val,palette[k])}">
    <input type="text" ${attr} value="${h(val)}" maxlength="7" spellcheck="false"></span>`;
  else if(type==='range') input=`<span class="row"><input type="range" min="0" max="40" ${attr} value="${h(val)}">
    <output>${h(val)} px</output></span>`;
  else input=`<input ${attr} type="text"
    ${type==='list'?'data-list="1"':''} value="${h(type==='list'?val.join(', '):val)}" placeholder="${h(hint)}" spellcheck="false">`;
  return `<label class="field">${h(label)}${input}</label>`;
}
function assetPreview(value) {
  return typeof value==='string' && /^data:image\/png;base64,[A-Za-z0-9+/]+={0,2}$/.test(value)?value:'';
}
// Paths participate in undo. The decoded previews stay out of the project
// and history, and are delivered by the native host only.
const assetCache=new Map();
let assetRevision=0;
let autoSources='';
function iconInputs() {
  return JSON.stringify([project.autoupdate?.executable,project.shortcuts,
    project.modules.map(({kind,path,target,required,selected})=>[kind,path,target,required,selected])]);
}
function imageVariable(kind,src) {
  document.documentElement.style.setProperty('--project-'+kind,src?'url("'+src+'")':'none');
}
function cacheAsset(kind,path,preview) {
  const src=assetPreview(preview);
  const key=kind+':'+path;
  assetCache.delete(key);
  if(src) assetCache.set(key,src);
  if(assetCache.size>4) assetCache.delete(assetCache.keys().next().value);
  host[kind+'_preview']=src;
  imageVariable(kind,src);
}
function refreshAssets() {
  autoSources=iconInputs();
  if(host.mode==='studio') send('refresh-assets',{project,revision:++assetRevision});
}
function syncAssets() {
  assetRevision++;
  let missing=false;
  for(const [kind,path] of [['icon',project.icon],['background',project.theme.background_image]]){
    const url=assetCache.get(kind+':'+path)||'';
    host[kind+'_preview']=url;
    imageVariable(kind,url);
    if(!url && (path || kind==='icon')) missing=true;
  }
  if(missing) refreshAssets();
}
function backdropSettings(style) {
  const poster=style.layout==='poster';
  const hasBackdrop=style.backdrop && style.backdrop!=='none';
  const path=style.background_image;
  const selected=style.backdrop==='image';
  return `<div class="backdrop-controls">
    <div class="backdrop-source" data-asset="background">
      ${field('theme.backdrop','배경 이미지','select','',{none:'없음',ferris:'페리스',image:'이미지 파일'})}
      ${button('pick-asset:background','open','파일 선택','배경 이미지 파일 선택','outline')}
      ${path?`<div class="asset-path">
        <span title="${h(path)}" tabindex="0">${h(path)}</span>
        ${!selected?'<small title="배경 이미지에서 이미지 파일을 선택하면 다시 사용할 수 있습니다.">미사용</small>':''}
        ${button('clear-asset:background','close','','배경 이미지 지정 해제','danger')}
      </div>`:selected?'<small>배경에 사용할 파일을 선택하세요.</small>':''}
    </div>
    ${hasBackdrop?`<div class="cols">
      ${field('theme.image_fit','이미지 크기','select','',{contain:'맞추기',cover:'채우기'})}
      ${field('theme.image_position','이미지 위치','select','',{auto:'자동',left:'왼쪽',center:'가운데',right:'오른쪽'})}
    </div>`:''}
    ${poster?field('theme.content_position','본문 위치','select','',{right:'오른쪽',left:'왼쪽'}):
      !hasBackdrop?field('theme.welcome_art','시작 일러스트','select','',{ferris:'꼬마 페리스',package:'패키지 · 사이드바',none:'없음'}):''}
  </div>`;
}
function licenseSettings(path) {
  return `<div class="license-editor">
    <div class="row"><strong>사용권 전문</strong><div class="spacer"></div>
      ${button('edit-eula','fit','큰 창에서 편집')}</div>
    <textarea aria-label="사용권 전문" data-bind="${path}body" spellcheck="false">\n${h(project.steps[page].body)}</textarea>
    <div class="cols">
      ${button('standard-eula','refresh','기본 약관','설치 언어의 기본 문안 적용','outline')}
      ${button('import-eula','open','불러오기','UTF-8 텍스트 파일에서 약관 불러오기','outline')}
    </div>
    <small>시작 화면 다음에 표시됩니다. 기본 문안은 예시이므로 배포 전에 검토하세요.</small>
  </div>`;
}
function inspector() {
  const step=project.steps[page], path=`steps.${page}.`;
  const style=project.theme;
  const selected=presetName(style);
  const fontOptions=Object.fromEntries([...fonts,style.font].map(name=>[name,name]));
  const expanded=$('.step-settings')?.open??true;
  return `<div class="inspector design-inspector">
    <details class="step-settings" ${expanded?'open':''}>
    <summary class="heading">${icon('project',16)}<strong>단계 속성</strong><div class="spacer"></div>${icon('down',15)}</summary>
    ${!step?'':`<div class="group">
      ${field(path+'title','제목')}
      ${step.kind==='license'?licenseSettings(path):field(path+'body','본문','area')}
      ${step.kind!=='install'?field(path+'next','버튼 문구','text','자동'):''}
      <details class="tokens"><summary>사용 가능한 변수</summary>
        <p>{name}　{version}　{publisher}<br>{description}　{directory}</p></details>
    </div>`}
    </details>
    <div class="heading">${icon('theme',16)}<strong>전체 테마</strong><div class="spacer"></div><span id="preset-name">${selected}</span></div>
    <div class="group">
      <div class="presets" role="group" aria-label="테마 템플릿">${presets.map(({name,theme:{accent,sidebar,welcome_art}},i)=>
        `<button data-action="preset:${i}" title="${name} · ${welcome_art==='ferris'?'페리스':'패키지'} 일러스트" aria-label="${name}" aria-pressed="${name===selected}"
          style="background:linear-gradient(135deg,${sidebar} 49%,${accent} 50%)">${icon('check',15)}</button>`).join('')}</div>
      <div class="layouts" role="group" aria-label="화면 배치">${Object.entries(layouts).map(([key,name])=>
        `<button data-action="layout:${key}" aria-pressed="${style.layout===key}" class="${style.layout===key?'selected':''}"><i class="sample-${key}"></i>${name}</button>`).join('')}</div>
      ${field('theme.chromeless','창 테두리와 제목 표시줄 숨기기','bool')}
      ${field('theme.resizable','창 크기 조절 및 최대화 허용','bool')}
      ${backdropSettings(style)}
      <div class="colors">${field('theme.accent','강조색','color')+field('theme.sidebar','배너','color')
        +field('theme.background','배경','color')+field('theme.foreground','본문','color')}</div>
      ${field('theme.radius','모서리 반경','range')+field('theme.font','글꼴','select','',fontOptions)}
    </div>
  </div>`;
}
function addRow(path,label,renderRow) {
  return `<div class="row"><h3>${label}</h3><div class="spacer"></div>${button('insert:'+path,'plus','추가')}</div>
    <div class="records">${project[path].map((_,i)=>`<div class="record">${renderRow(`${path}.${i}.`)}${button('delete:'+path+':'+i,'trash','','삭제','danger')}</div>`).join('')}</div>`;
}
const autoUpdateDefaults={executable:'',args:[],notice:'',timeout_secs:15,force_close:false};
function autoUpdateConfigured() {
  const {executable,args,notice,timeout_secs,force_close}=project.autoupdate;
  return !!(executable || args.length || notice || timeout_secs!==autoUpdateDefaults.timeout_secs || force_close);
}
const projectSections={
  package:'패키지 형식', 'app-settings':'제품 정보', system:'Windows 설정', settings:'설정 유지',
  autoupdate:'자동 업데이트', services:'시스템 서비스', drivers:'PnP 드라이버'
};
function projectNav() {
  const icons={package:'modules','app-settings':'welcome',system:'project',settings:'refresh',autoupdate:'install',services:'services',drivers:'drivers'};
  return `<nav class="navigator project-nav">
    <div class="heading"><strong>프로젝트 설정</strong></div>
    <div class="nav-list">${Object.entries(projectSections).map(([id,label])=>
      `<button data-action="section:${id}" class="nav-item${id==='package'?' selected':''}">${icon(icons[id],17)}${label}
      ${['drivers','services'].includes(id)?`<span class="spacer"></span><span class="number">${project[id]?.length||0}</span>`:''}</button>`).join('')}
    </div>
  </nav>`;
}
function updateProjectNav() {
  const sheet=$('.project-sheet');
  if(!sheet) return;
  let current='package';
  for(const section of sheet.querySelectorAll('section')) {
    if(section.getBoundingClientRect().top<=sheet.getBoundingClientRect().top+48) current=section.id;
  }
  if(sheet.scrollTop+sheet.clientHeight>=sheet.scrollHeight-1) current=sheet.dataset.target||'drivers';
  else delete sheet.dataset.target;
  for(const btn of document.querySelectorAll('.project-nav button')) {
    btn.classList.toggle('selected',btn.dataset.action==='section:'+current);
  }
}
function info(text,warning=false) {
  return `<p class="hint${warning?' warning':''}">${icon(warning?'alert':'info',16)}<span>${h(text)}</span></p>`;
}
function packageIssues() {
  const issues=[];
  if((includesMsi()||isMachine()) && project.app.id.toLowerCase()==='my-app')
    issues.push('배포 전에 고유한 제품 ID를 입력하세요. ID와 설치 범위가 같으면 Windows Installer가 같은 제품으로 인식합니다.');
  if(!isMachine() && (project.services?.length||project.drivers?.length)) issues.push('서비스와 드라이버를 사용하려면 모든 사용자 범위를 선택하세요.');
  if(isMachine() && project.modules.some(m=>m.kind!=='local')) issues.push('원격 다운로드와 소스 빌드는 현재 사용자 범위에서만 실행됩니다. 설치 범위를 변경하거나 모듈을 로컬 파일로 바꾸세요.');
  if(isMachine() && autoUpdateConfigured()) issues.push('앱 자동 업데이트가 설정되어 있습니다. 현재 사용자 범위로 변경하거나 자동 업데이트 설정을 초기화하세요.');
  return issues;
}
function packageOptions() {
  return `<section id="package">
    <div class="row"><h2>${projectSections.package}</h2><div class="spacer"></div>
      ${button('summary','review','배포 요약','배포 요약 보기','outline')}</div>
    <small>${h(host.root)}</small>
    <div class="cols">${field('package_format','프로젝트 기본 형식','select','',{exe:'EXE · RS Installer',msi:'MSI · Windows Installer'})+
      field('scope','설치 범위','select','',{user:'현재 사용자',machine:'모든 사용자 · 관리자 권한 필요'})}</div>
    <label class="build-choice">
      <input id="build-both" type="checkbox" ${buildBoth?'checked':''}>
      <span>EXE와 MSI 함께 빌드
        <small>두 파일은 같은 설치 패키지를 사용합니다. 선택을 해제하면 이번 Studio 세션에서 프로젝트 기본 형식만 빌드합니다.</small>
      </span>
    </label>
    ${isMachine()?info('모든 사용자용 EXE와 MSI는 Windows Installer를 사용합니다. 설치 경로가 고정되며 로컬 모듈만 배포할 수 있습니다. 사용자 지정 스크립트와 앱 자동 업데이트는 실행되지 않습니다.'):''}
    ${isMachine()||includesMsi()?field('msi_ignore_script',buildBoth?'EXE와 MSI 모두에서 JavaScript 훅 제외':
      buildFormats()+'에서 JavaScript 훅 제외','bool'):''}
    <div id="package-issues">${packageIssues().map(text=>info(text,true)).join('')}</div>
  </section>`;
}
function iconSettings() {
  const src=assetPreview(host.icon_preview);
  const path=project.icon;
  return `<div class="app-icon-settings" data-asset="icon">
    <div class="icon-preview">${src?`<img alt="앱 아이콘 미리 보기" src="${src}">`:icon('modules',24)}</div>
    <div class="asset-caption">
      <strong>앱 아이콘${path?'':' · 자동 선택'}</strong>
      ${path?`<span title="${h(path)}" tabindex="0">${h(path)}</span>`:
        '<small>로컬 EXE의 아이콘을 우선 사용하며, 없으면 Studio 아이콘을 사용합니다.</small>'}
    </div>
    ${button('pick-asset:icon','open','PNG 또는 ICO 선택','앱 아이콘 선택 (PNG, ICO)','outline')}
    ${button('clear-asset:icon','refresh','자동 선택','아이콘 지정 해제 후 자동 선택','',!path)}
  </div>`;
}
function appSettings() {
  return `<section id="app-settings">
    <h2>${projectSections['app-settings']}</h2>
    ${iconSettings()}
    <div class="cols">${field('app.name','제품 이름')+field('app.version',includesMsi()||isMachine()?'버전 · 최대 255.255.65535':'버전')+field('app.id','제품 ID')
      +field('app.publisher','게시자')+field('app.install_dir','기본 경로 · '+installBase()+' 하위')+field('script','설치 스크립트 파일')}</div>
    ${field('app.description','제품 설명','area')}
    ${field('wizard_language','설치 마법사 언어','select','',{ko:'한국어',en:'English'})}
    <small>기본 버튼과 안내 문구에 적용됩니다. 직접 입력한 제목, 본문, 버튼 문구와 모듈 이름은 그대로 표시됩니다.</small>
  </section>`;
}
function windowsSettings() {
  return `<section id="system">
    <h2>${projectSections.system}</h2>
    ${field('register_uninstaller','Windows 설치된 앱에 등록','bool')}
    <h3>설치 요구 사항</h3>
    <div class="cols">${field('requirements.min_free_mb','최소 여유 공간 (MiB)','number')
      +field('requirements.tools','필요한 도구 (쉼표로 구분)','list','cargo, git')}</div>
    ${addRow('shortcuts','바로 가기',p=>field(p+'name','이름')+field(p+'path','설치된 파일')+
      field(p+'location','위치','select','',{desktop:'바탕 화면',start_menu:'시작 메뉴'}))}
    <small>실행할 EXE를 찾으면 설치 완료 화면에서 바탕화면 아이콘 만들기가 기본으로 선택됩니다.</small>
    ${addRow('registry','레지스트리 · '+(isMachine()?'HKLM':'HKCU'),p=>field(p+'key','키','text','Software\\MyApp')+
      field(p+'name','이름')+field(p+'value','문자열 값')+field(p+'preserve','설정 유지','bool'))}
  </section>`;
}
function maintenanceSettings() {
  return `<section id="settings">
    <h2>${projectSections.settings}</h2>
    <small>설치 폴더를 기준으로 설정 파일의 상대 경로를 한 줄에 하나씩 입력하세요.</small>
    ${field('settings.files','유지할 설정 파일','paths','config/preferences.json\nsettings.ini')}
    ${info('유지할 레지스트리 값은 Windows 설정에서 각 항목의 ‘설정 유지’를 선택하세요.')}
    <small>${isMachine()?'로컬 모듈에 포함된 설정 파일을 지정하세요.':
      '업데이트 시 설정을 변환하려면 스크립트에 migrateSettings(ctx)를 추가하세요. 이전 버전으로 롤백해도 변환 전의 설정은 복원되지 않습니다.'}</small>
  </section>`;
}
function restartHint() {
  const shortcuts=project.shortcuts.filter(s=>/\.exe$/i.test(s.path));
  const target=shortcuts.find(s=>s.location==='start_menu')??shortcuts[0];
  return target?'자동 선택 · '+target.path:'자동 선택 또는 직접 입력 (bin/app.exe)';
}
function autoUpdateSettings() {
  if(isMachine()) return `<section id="autoupdate">
    <div class="row">${icon('install',20)}<h2>${projectSections.autoupdate}</h2></div>
    <div class="row">${info('앱을 종료하고 다시 실행하는 자동 업데이트는 현재 사용자 범위에서만 지원합니다.',autoUpdateConfigured())}
      ${button('jump:package','up','범위 설정')}
      ${autoUpdateConfigured()?button('reset-autoupdate','refresh','설정 초기화','자동 업데이트 설정 초기화','outline'):''}</div>
  </section>`;
  return `<section id="autoupdate">
    <div class="row">${icon('install',20)}<h2>${projectSections.autoupdate}</h2><div class="spacer"></div>
      ${buildBoth||!isMsi()?'<code>setup.exe --autoupdate</code>':''}
      ${includesMsi()?'<code>rsi install setup.msi --autoupdate</code>':''}</div>
    ${info('설치 마법사를 건너뜁니다. 현재 사용자 세션에서 설치 기록으로 확인된 앱 프로세스에 종료를 요청하고, 업데이트 후 지정한 앱을 다시 실행합니다.')}
    ${field('autoupdate.executable','다시 실행할 EXE · 설치 폴더 기준 상대 경로','text',restartHint())}
    <small>비워 두면 시작 메뉴, 바탕 화면 순서로 EXE 바로 가기를 찾습니다. 바로 가기가 없으면 설치된 EXE가 하나일 때만 자동 선택합니다.</small>
    <div class="cols">
      ${field('autoupdate.args','실행 인수 · 한 줄에 하나씩','args','--workspace\nMy Projects')}
      ${field('autoupdate.notice','중요 공지 · 입력 시 사용자 확인 필요','area','예) 업데이트를 시작하기 전에 작업을 저장하세요.')}
    </div>
    <small>공지는 설치 파일에 서명할 때 함께 포함됩니다. 비워 두면 공지 확인 없이 진행합니다.</small>
    <div class="cols stop-options">
      ${field('autoupdate.timeout_secs','정상 종료 대기 시간 (초) · 1~120','number','',{min:1,max:120,required:true})}
      ${field('autoupdate.force_close','대기 시간 초과 시 앱 강제 종료','bool')}
    </div>
    ${info('강제 종료하면 저장하지 않은 작업이 사라질 수 있습니다. 선택하지 않으면 앱이 제시간에 종료되지 않을 때 업데이트를 중단합니다.',true)}
  </section>`;
}
function serviceRow(p,service) {
  return `<div class="cols">${field(p+'name','서비스 이름','text','NotesWorker')+field(p+'display_name','표시 이름','text','Notes Worker')}</div>
    ${field(p+'path','설치 폴더 기준 서비스 실행 파일','text','bin/worker.exe')}
    ${field(p+'description','설명')}
    <div class="cols">${field(p+'account','실행 계정','select','',{local_service:'LocalService',network_service:'NetworkService'})+
      field(p+'start','시작 유형','select','',{manual:'수동',auto:'자동',disabled:'사용 안 함'})}</div>
    ${field(p+'start_on_install','설치할 때 서비스 시작','bool','',{},service.start==='disabled')}`;
}
function driverRow(p) {
  return `${field(p+'id','드라이버 ID','text','notes-device')}
    <div class="cols">${['inf','catalog'].map(key=>`<div class="pick">${field(p+key,key==='inf'?'INF 파일':'서명된 카탈로그','text',key==='inf'?'driver/device.inf':'driver/device.cat')}
      ${button('pick-driver:'+p+key,'open','',key==='inf'?'INF 파일 선택':'카탈로그 선택','outline')}</div>`).join('')}</div>
    ${field(p+'sha256','카탈로그 SHA-256','text','신뢰한 공급업체에서 받은 64자리 해시')}
    ${field(p+'install','등록 시 일치하는 장치에도 설치 요청','bool')}`;
}
function machineSettings(path,title,help,row) {
  const records=project[path]||[];
  return `<section id="${path}">
    <div class="row">${icon(path,20)}<h2>${projectSections[path]}</h2><div class="spacer"></div>
      ${button('insert:'+path,'plus',title+' 추가',title+' 추가','outline',!isMachine())}</div>
    ${!isMachine()?`<div class="row">${info('설치 범위를 ‘모든 사용자’로 변경하면 설정할 수 있습니다.',!!records.length)}
      ${button('jump:package','up','범위 설정')}</div>`:`<small>${h(help)}</small>`}
    ${records.map((record,i)=>`<div class="system-record">
      <div class="row"><b>${title} ${i+1}</b><div class="spacer"></div>${button('delete:'+path+':'+i,'trash','삭제',title+' 삭제','danger')}</div>
      ${row(`${path}.${i}.`,record)}
    </div>`).join('')}
  </section>`;
}
function projectEditor() {
  return `${projectNav()}<div class="sheet project-sheet"><div class="form">
    ${packageOptions()+appSettings()+windowsSettings()+maintenanceSettings()+autoUpdateSettings()}
    ${machineSettings('services','서비스','필수 로컬 모듈에 포함된 x64 Windows 서비스 실행 파일을 지정하세요. 일반 데스크톱 앱은 서비스로 사용할 수 없습니다.',serviceRow)}
    ${machineSettings('drivers','드라이버','프로젝트 안의 전용 폴더에 INF와 CAT를 함께 넣으세요. 해당 폴더 전체를 배포합니다. 드라이버 저장소 등록은 관리자 권한으로 CLI에서 별도 적용하세요.',driverRow)}
  </div></div>`;
}
function packageSummary() {
  resetWizard();
  const rows=[
    ['제품',project.app.name+' '+project.app.version],['출력 형식',buildFormats()],
    ['범위',isMachine()?'모든 사용자 · 관리자 권한 필요':'현재 사용자'],
    ['경로',installBase()+'\\'+project.app.install_dir],
    ['기본 모듈',selection().map(m=>m.name).join(', ')||'없음'],
    ['사용권 계약',project.steps.some(s=>s.kind==='license')?'동의 필요':'없음'],
    ['스크립트',skipsScript()?'실행 안 함':project.script],
    ['서비스',project.services?.map(s=>s.name).join(', ')||'없음'],
    ['드라이버',project.drivers?.length?`${project.drivers.length}개 · CLI에서 별도 등록`:'없음']
  ];
  ask('배포 요약',`<dl class="package-summary">${rows.map(([label,value])=>`<dt>${label}</dt><dd>${h(value)}</dd>`).join('')}</dl>
    ${packageIssues().map(s=>info(s,true)).join('')}`,'닫기');
}
function tlsPolicy(url) {
  return url.trim() && !/^https:\/\//i.test(url.trim())
    ? info('다운로드 URL은 https://로 시작해야 합니다.',true)
    : '<small>다운로드는 HTTPS만 허용합니다. 인증서를 내장하면 같은 호스트와 포트로만 리디렉션할 수 있습니다.</small>';
}
function tlsSettings(module) {
  const {tls}=module;
  const mode=tls?.mode==='ca'?'tlsCa':'tlsServer';
  const action=tls?'로 교체':' 가져오기';
  return `<section class="tls-settings" aria-label="HTTPS 인증서 검증">
    <div class="row">${icon('validate',18)}<b>HTTPS 인증서 검증</b>
      <span class="tls-mode">${tls?wizardText.ko[mode]+' · '+tls.certificates.length+'개':'시스템 인증서로 검증'}</span>
      <div class="spacer"></div>${tls?button('reset-tls','refresh','시스템 인증서로 복원'):''}
    </div>
    ${tls?`<small>${tls.mode==='ca'?'내장한 CA를 통해 검증된 서버 인증서만 허용합니다.':'서버 인증서가 내장한 인증서 중 하나와 정확히 일치해야 합니다.'}
      호스트 이름과 유효 기간도 확인합니다.</small>
      <div class="tls-list"><small>인증서 지문 · SHA-256</small>${tlsFingerprints(tls)}</div>`:
      '<small>이 모듈을 다운로드할 때만 사용할 서버 인증서나 인증 기관(CA)을 지정할 수 있습니다.</small>'}
    <div class="row">
      ${button('import-tls:server','open','서버 인증서'+action,'서버 인증서'+action,'outline')}
      ${button('import-tls:ca','open','CA 인증서'+action,'CA 인증서'+action,'outline')}
      <small>공개 인증서 · PEM 최대 8개 또는 DER 1개</small>
    </div>
    <div id="tls-policy" role="status">${tlsPolicy(module.url)}</div>
  </section>`;
}
function moduleEditor() {
  const m=project.modules[item];
  if(!m) return `<div class="sheet"><div class="form"><h2>설치 모듈</h2>${button('add-module','plus','모듈 추가')}</div></div>`;
  const p=`modules.${item}.`;
  const deps=project.modules.map((other,i)=>i===item?'':button('dependency:'+i,
    m.depends.includes(other.id)?'check':'plus',other.id,other.name,m.depends.includes(other.id)?'on':'')).join('');
  return `<div class="sheet"><div class="form">
    <h2>모듈 설정</h2>
    ${isMachine()?info('모든 사용자에게 설치할 때는 로컬 파일만 사용할 수 있습니다. 서비스 실행 파일은 필수 로컬 모듈에 넣으세요.',m.kind!=='local'):''}
    <div class="cols">${field(p+'name','모듈 이름')+field(p+'id','모듈 ID')+
      field(p+'kind','가져오는 방법','select','',sourceKinds,isMachine()&&m.kind==='local')+field(p+'depends','의존 모듈 ID (쉼표로 구분)','list')}</div>
    ${deps?`<div class="dependency-list">의존 모듈 선택 ${deps}</div>`:''}
    ${field(p+'description','설명')}
    <div class="row">${field(p+'required','필수 설치','bool')+field(p+'selected','기본 선택','bool')}</div>
    <h3>${sourceKinds[m.kind]}</h3>
    ${m.kind==='local'?`<div class="pick">${field(p+'path','프로젝트 기준 상대 경로')+button('pick-folder','directory','폴더')+button('pick-file','license','파일')}</div>`:
      field(p+'url','다운로드 URL','text','https://')+field(p+'sha256','다운로드 파일 SHA-256','text','64자리 해시')+tlsSettings(m)+
      (m.kind==='download'?field(p+'archive','ZIP 압축 해제','bool'):
        `${field(p+'work_dir','소스 ZIP 루트 기준 작업 폴더')}
        <div class="row"><b>빌드 명령</b>${button('command','plus','추가')}</div>
        <small>PATH에서 찾을 수 있는 실행 파일과 인수를 행마다 JSON 배열로 입력하세요. Windows에서는 .cmd 및 .bat 파일을 사용할 수 없습니다.</small>
        ${m.commands.map((args,i)=>`<div class="pick"><input aria-label="명령 ${i+1}" spellcheck="false"
          data-command="${i}" value="${h(JSON.stringify(args))}">${button('drop-command:'+i,'trash','','삭제')}</div>`).join('')}
        ${field(p+'output','작업 폴더 기준 빌드 결과 경로')}`)}
    ${field(p+'target','설치 폴더 기준 대상 경로')}
    ${m.kind==='local'||m.archive?'':'<small>설치할 결과가 단일 파일인 경우 대상 경로에 파일 이름까지 지정하세요.</small>'}
  </div></div>`;
}

const hooks = ['beforeInstall','afterModule','afterInstall','migrateSettings','beforeUninstall'];
function textEditor(isScript) {
  const text=isScript ? script : JSON.stringify(project,null,2);
  const scriptLabel=isMachine()?'모든 사용자 범위에서는 실행되지 않음':
    skipsScript()?'JavaScript · '+buildFormats()+' 빌드에서 제외':'JavaScript';
  return `<section class="editor">
    <div class="heading">${icon(isScript?'script':'json')}${h(isScript?project.script:'installer.json')}
      <div class="spacer"></div><small>${isScript?scriptLabel:'읽기 전용'}</small></div>
    <div class="source"><pre id="lines" aria-hidden="true"></pre>
      <pre id="ink" aria-hidden="true"></pre>
      <textarea id="code" aria-label="${isScript?'설치 스크립트':'프로젝트 JSON'}"
       spellcheck="false" wrap="off" ${!isScript?'readonly':''}>\n${h(text)}</textarea></div>
    </section>
    ${!isScript?'':`<aside class="inspector">
      <div class="heading">${icon('script')}스크립트 도우미</div>
      <div class="group"><b>이벤트</b>
        ${hooks.map(name=>button('hook:'+name,'plus',name+'(ctx)','함수 추가 또는 이동','hook')).join('')}
      </div>
      <div class="group help">
        <b>컨텍스트 · ctx</b>
        <code>app, directory, modules, module, os, arch, language, variables, operation, previousVersion, upgrading, repairing</code>
        <span>업데이트 시 migrateSettings(ctx)에서 ctx.settings["config/app.ini"]로 기존 UTF-8 설정을 읽고 writeFile로 변환한 내용을 저장하세요. 프로젝트에서 설정 파일로 지정하고 기본 파일을 패키지에 포함해야 합니다.</span>
        <span>ctx.language는 마법사 언어입니다. ctx.variables는 CLI에서 --var 이름=값으로 전달합니다. 설치 기록에 저장되므로 비밀 값은 제외하세요.</span>
        <b>함수</b>
        <code>log(message)</code><span>설치 로그에 기록합니다.</span>
        <code>writeFile(path, text)</code><span>설치 중 임시 폴더에 UTF-8 파일을 생성합니다.</span>
        <code>writeIni(path, sections)</code><span>섹션별 설정을 담은 객체로 INI 파일을 생성합니다.</span>
        <code>writeIni("app.ini", { app: { language: ctx.language } })</code>
        <code>fail(message)</code><span>오류와 함께 작업을 중단합니다.</span>
      </div>
    </aside>`}`;
}
// Lightweight visual highlighting only. Project scripts are parsed and executed by Rust.
const syntax = /(\/\/[^\n]*)|("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`(?:\\.|[^`\\\n])*`)|(\b(?:function|return|if|else|for|of|in|while|let|const|var|switch|case|break|continue|throw|new|try|catch|finally|typeof|true|false|null|undefined)\b)|(\b\d+(?:\.\d+)?\b)|(\b\w+(?=\s*\())/g;
function updateHighlighting(text) {
  const pre=$('#ink');
  if (text.length>300000) {
    pre.textContent=text;
    return;
  }
  let markup='', pos=0;
  for(const match of text.matchAll(syntax)) {
    const cls=match[1]?'comment':match[2]?'string':match[3]?'keyword':match[4]?'number':'function';
    markup+=h(text.slice(pos,match.index))+`<span class="tok-${cls}">${h(match[0])}</span>`;
    pos=match.index+match[0].length;
  }
  pre.innerHTML=markup+h(text.slice(pos))+'\n';
}
function syncEditor() {
  const editor=$('#code');
  const ink=$('#ink');
  // Keep the overlay's clipping area equal to the native textarea's scrollbar-free area.
  ink.style.width=editor.clientWidth+'px';
  ink.style.height=editor.clientHeight+'px';
  ink.scrollTop=$('#lines').scrollTop=editor.scrollTop;
  ink.scrollLeft=editor.scrollLeft;
}
function updateLines() {
  const editor=$('#code');
  if(!editor) return;
  const n=editor.value.split('\n').length;
  if (+$('#lines').dataset.lines!==n) {
    $('#lines').dataset.lines=n;
    $('#lines').textContent=Array.from({length:n},(_,i)=>i+1).join('\n');
  }
  updateHighlighting(editor.value);
  syncEditor();
}
function insertHook(name) {
  const editor=$('#code');
  let pos=script.indexOf('function '+name+'(');
  if(pos===-1) {
    const suffix=`\nfunction ${name}(ctx) {\n  \n}\n`;
    script+=suffix;
    editor.value=script;
    pos=script.length-3;
    remember();
    updateLines();
  }
  editor.focus();
  editor.setSelectionRange(pos,pos);
  editor.scrollTop=22*(script.slice(0,pos).split('\n').length-3);
}
function updateCanvas() {
  const stage=$('#stage');
  if(!stage) return;
  const scale=zoom || Math.min((stage.clientWidth-42)/820,(stage.clientHeight-50)/(project.theme.chromeless?540:572),1.15);
  $('#stage .preview-frame').style.zoom=Math.max(.25,scale);
  $('#zoom').textContent=Math.round(scale*100)+'%';
}
function statusBar() {
  if (!$('#state')) return;
  const edited=history[position]!==saved;
  $('#dirty').textContent=edited?'●':'';
  $('#state').innerHTML=busy?`<span class="spinner"></span> ${h(actionNames[busy])} 중…`:
    edited?'수정됨':icon('check',15)+' 저장됨';
  $('[data-action="undo"]').disabled=position<1;
  $('[data-action="redo"]').disabled=position>=history.length-1;
  for (const action of ['save','validate','build','open','new']) {
    $('button[data-action="'+action+'"]').disabled=!!busy;
  }
}
function studio() {
  const body=tab==='design'?navigatorPanel()+canvas()+inspector():
    tab==='modules'?navigatorPanel()+moduleEditor():tab==='project'?projectEditor():textEditor(tab==='script');
  return `<div class="studio">${topbar()}<div class="workspace">${rail()}${body}</div>${status()}${logPanel()}</div>`;
}
function render(keepScroll=true) {
  const scroll=['.inspector','.nav-list','.sheet'].map(sel=>[sel,$(sel)?.scrollTop||0]);
  if (host.mode==='wizard') {
    app.innerHTML=`<div id="wizard">${wizard(wiz.step)}</div>`;
  } else if (preview) {
    app.innerHTML=`<div class="simulation"><div class="demo-head">${icon('play')} 미리 보기 · 실제 설치는 진행되지 않습니다.
      ${button('cancel','close','닫기','미리 보기 종료 (Esc)','outline')}</div>
      ${previewFrame(wiz.step,'wizard')}</div>`;
  } else {
    app.innerHTML=studio();
    if(keepScroll) for(const [sel,top] of scroll) if($(sel)) $(sel).scrollTop=top;
    $('.project-sheet')?.addEventListener('scroll',updateProjectNav);
    updateProjectNav();
    updateCanvas();
    statusBar();
    updateLines();
    $('#code')?.addEventListener('scroll',syncEditor);
    renderLog();
  }
  observeLicense();
}
function updatePreview() {
  if ($('#canvas-view')) {
    $('#canvas-view').innerHTML=wizard(page);
    observeLicense();
    const title=$('.nav-item.selected small');
    if (title) title.textContent=insertVariables(project.steps[page].title);
  }
}
function renderLog() {
  const panel=$('.log-panel');
  if (!panel) return;
  panel.hidden=!outputOpen;
  $('[data-action="log"]').innerHTML=icon('terminal',15)+' 출력 '+icon(outputOpen?'down':'up',14);
  $('#logs').innerHTML=output.map(({time,msg,kind})=>
    `<div class="${kind}"><time>${time}</time><span>${h(msg)}</span></div>`).join('') || '<small>아직 출력이 없습니다.</small>';
  $('#logs').scrollTop=$('#logs').scrollHeight;
}
function log(msg,kind='',show=false) {
  output.push({time:new Date().toLocaleTimeString('en-GB'),msg,kind});
  if(output.length>300) output.shift();
  if(show) outputOpen=true;
  renderLog();
}
function ask(title,contents,accept,callback) {
  if ($('#prompt')) return;
  const dialog=document.createElement('dialog');
  dialog.id='prompt';
  if(host.mode==='wizard'||preview) dialog.lang=language();
  dialog.innerHTML=`<h3>${h(title)}</h3>${contents}<form method="dialog">
    ${callback?`<button value="cancel" autofocus>${dialogText('cancel')}</button>`:''}<button value="ok" class="primary">${h(accept)}</button></form>`;
  app.append(dialog);
  dialog.addEventListener('close',()=>{
    dialog.remove();
    if(dialog.returnValue==='ok') callback?.();
  });
  dialog.showModal();
  return dialog;
}
function notice(message) {
  ask('RS Installer',`<p>${h(message)}</p>`,dialogText('ok'));
}
function confirmDiscard(callback) {
  if (busy) return notice('작업이 끝난 후 다시 시도하세요.');
  if(history[position]===saved && !$('input:invalid')) callback();
  else ask('변경 사항 버리기','<p>저장하지 않은 변경 사항이 사라집니다.</p>','버리기',callback);
}
function closeWindow(confirmShortcut=false) {
  if (preview) {
    preview=false;
    resetWizard();
    render();
  } else if(host.mode==='studio') confirmDiscard(()=>send('quit'));
  else if(wiz.running) ask(t('stop'),`<p>${t('stopQuestion')}</p>`,t('stop'),()=>send('cancel'));
  else if(wiz.done && wiz.desktopShortcut) {
    if(wiz.finishing) return;
    // After a shortcut error only an explicit Retry may write again.
    if(wiz.error && !confirmShortcut) return send('quit');
    wiz.finishing=true;
    wiz.error='';
    refreshWizard();
    send('finish',{desktopShortcut:wiz.desktopShortcut.checked!==false});
  } else send('quit');
}

function snapshot() {
  return JSON.stringify({project,script});
}
function remember(key='') {
  const next=snapshot(), now=Date.now();
  if(next===history[position]) return;
  history.splice(position+1);
  if(key && key===lastEdit && now-lastTime<700 && history[position]!==saved) history[position]=next;
  else {
    history.push(next);
    if(history.length>Math.min(80,Math.max(4,Math.floor(16e6/next.length)))) history.shift();
    position=history.length-1;
  }
  lastEdit=key;
  lastTime=now;
  statusBar();
}
function undo(dir) {
  if(!history[position+dir]) return;
  position+=dir;
  ({project,script}=JSON.parse(history[position]));
  syncAssets();
  item=Math.max(0,Math.min(project.modules.length-1,item));
  page=Math.max(0,Math.min(project.steps.length-1,page));
  lastEdit='';
  resetWizard();
  render();
}
function changeSource(m,kind) {
  const {url='',sha256=''}=m;
  for(const key of ['url','sha256','path','commands','output','work_dir','archive']) delete m[key];
  if(kind==='local') {
    delete m.tls;
    m.path='payload';
  } else if(kind==='download') Object.assign(m,{url,sha256,archive:true});
  else Object.assign(m,{url,sha256,commands:[['cargo','build','--release','--locked']],work_dir:'',
    output:'target/release/app.exe',target:m.target||'app.exe'});
}
// Keep the agreement with its welcome page even during reordering. An installer
// with no welcome page must show the agreement before the other authored steps.
function placeLicense() {
  const steps=project.steps, selected=steps[page];
  const index=steps.findIndex(step=>step.kind==='license');
  if(index<0) return;
  const [license]=steps.splice(index,1);
  steps.splice(steps.findIndex(step=>step.kind==='welcome')+1,0,license);
  page=steps.indexOf(selected);
}
function replaceLicense(body,confirm=false) {
  const step=project.steps[page];
  if(step?.kind!=='license'||typeof body!=='string'||body===step.body) return;
  const apply=()=>{
    step.body=body;
    remember();
    resetWizard();
    render();
  };
  if(confirm && step.body.trim() && !Object.values(host.eula_templates).includes(step.body))
    ask('사용권 전문 바꾸기','<p>현재 편집한 약관을 새 문안으로 바꾸시겠습니까?</p>','바꾸기',apply);
  else apply();
}
function move(from,to) {
  const list=tab==='design'?project.steps:project.modules;
  if(tab==='design' && list[from]?.kind==='license') return;
  if(fixedTail()) {
    if(from>=list.length-2) return;
    to=Math.min(to,list.length-3);
  }
  if(to<0||to>=list.length||from===to) return;
  list.splice(to,0,list.splice(from,1)[0]);
  if(tab==='design') {
    page=to;
    placeLicense();
  }
  else item=to;
  remember();
  render();
  $('.nav-item.selected')?.scrollIntoView({block:'nearest'});
}
function addStep(kind) {
  if(kind==='license' && project.steps.some(s=>s.kind==='license')) return;
  const index=project.steps.findIndex(s=>s.kind==='install');
  page=kind==='finish'?project.steps.length:
    kind==='install'?Math.max(0,project.steps.length-1):
    Math.min(page+1, index<0 ? project.steps.length : index);
  const body=kind==='license'?host.eula_templates[language()]:'';
  project.steps.splice(page,0,{kind,title:t(kind),body,next:''});
  placeLicense();
}
function addModule() {
  let n=1;
  while(project.modules.some(m=>m.id==='module-'+n)) n++;
  item=project.modules.length;
  project.modules.push({kind:'local',id:'module-'+n,name:(language()==='en'?'New module ':'새 모듈 ')+n,description:'',required:false,
    selected:true,depends:[],target:'',path:'payload'});
}
function insertRecord(path) {
  const records=project[path] ??= [];
  switch(path) {
    case 'registry': records.push({key:'Software\\'+project.app.id,name:'',value:'',preserve:false});break;
    case 'shortcuts': records.push({name:project.app.name,path:'',location:'start_menu'});break;
    case 'services':
      records.push({name:'',display_name:'',description:'',path:'',account:'local_service',start:'manual',start_on_install:false});
      break;
    case 'drivers':
      records.push({id:'',inf:'',catalog:'',sha256:'',install:false});
      break;
  }
}

const actionNames={save:'저장',validate:'검증',build:'빌드'};
let pending='';
let tlsPicker=null;
function studioAction(key,arg,idx) {
  if(key==='studio-theme') {
    host.studio_theme=host.studio_theme==='mint'?'ferris':'mint';
    document.documentElement.dataset.studioTheme=host.studio_theme;
    $('.studio-switch').outerHTML=studioThemeButton();
    $('.studio-switch').focus({preventScroll:true});
    send(key,{theme:host.studio_theme});
    return;
  }
  const design=tab==='design', current=design?page:item;
  const list=design?project.steps:project.modules;
  const invalid=$('input:invalid');
  if (invalid && !['close','open','new','undo','redo','drop-command','remove'].includes(key)) {
    invalid.reportValidity();
    return;
  }
  menuOpen=key==='menu'?!menuOpen:false;
  switch(key) {
    case 'new':case 'open':return confirmDiscard(()=>send(key));
    case 'undo':case 'redo':return undo(key==='undo'?-1:1);
    case 'save':case 'validate':case 'build':
      if (busy) return;
      busy=key;
      pending=history[position];
      statusBar();
      log((key==='build'?buildFormats()+' ':'')+actionNames[key]+' 시작','',key!=='save');
      send(key,key==='build'?{project,script,both:buildBoth}:{project,script});
      return;
    case 'summary':return packageSummary();
    case 'reset-autoupdate':
      project.autoupdate={...autoUpdateDefaults};
      break;
    case 'preview':
      if(!project.steps.length) return notice('설치 단계를 추가하세요.');
      preview=true;
      resetWizard();
      return render();
    case 'log':outputOpen=!outputOpen; return renderLog();
    case 'clear':output=[];return renderLog();
    case 'tab':
      tab=arg;
      if(!project.icon && (tab==='design'||tab==='project') && autoSources!==iconInputs()) refreshAssets();
      resetWizard();return render(false);
    case 'jump':case 'section':
      $('.project-sheet').dataset.target=arg;
      document.getElementById(arg).scrollIntoView({block:'start'});
      return updateProjectNav();
    case 'choose':if(design) page=+arg; else item=+arg;break;
    case 'menu':break;
    case 'enable-eula':addStep('license');break;
    case 'add-step':addStep(arg);break;
    case 'standard-eula':return replaceLicense(host.eula_templates[language()],true);
    case 'import-eula':return send('import-eula');
    case 'edit-eula': {
      const dialog=ask('사용권 계약 편집','<textarea class="license-draft" aria-label="약관 본문" spellcheck="false"></textarea>',
        '적용',()=>replaceLicense(editor.value));
      const editor=dialog.querySelector('textarea');
      editor.value=list[page].body;
      editor.focus();
      return;
    }
    case 'add-module':addModule();break;
    case 'layout': {
      const style=project.theme;
      if(arg==='poster' && style.layout!=='poster' && style.backdrop==='none'){
        Object.assign(style,{backdrop:'ferris',image_position:'auto',content_position:'right',image_fit:'contain'});
      } else if(style.layout==='poster' && arg!=='poster') {
        style.backdrop='none';
      }
      style.layout=arg;
      break;
    }
    case 'preset': {
      // Keep the author's layout and typography when switching palettes.
      const {accent,sidebar,background,foreground,welcome_art,radius}=presets[arg].theme;
      Object.assign(project.theme,{accent,sidebar,background,foreground,welcome_art,radius});
      break;
    }
    case 'up':case 'down':return move(current,current+(key==='up'?-1:1));
    case 'remove':
      list.splice(current,1);
      if(design) {
        page=Math.max(0,Math.min(current,list.length-1));
        placeLicense();
      }
      else item=Math.max(0,Math.min(current,list.length-1));
      break;
    case 'smaller':case 'larger':case 'fit':
      zoom=key==='fit'?0:Math.min(1.5,Math.max(.25,parseFloat($('#zoom').textContent)/100+(key==='smaller'?-.1:.1)));
      return updateCanvas();
    case 'hook':return insertHook(arg);
    case 'pick-asset':return send('pick-asset',{kind:arg});
    case 'clear-asset':
      if(arg==='icon') {
        project.icon=host.icon_preview='';
        refreshAssets();
      } else {
        project.theme.background_image=host.background_preview='';
        if(project.theme.backdrop==='image') project.theme.backdrop='none';
      }
      break;
    case 'import-tls': {
      if(tlsPicker) return;
      const module=project.modules[item];
      tlsPicker={module,url:module.url,mode:arg};
      return send(key,{mode:arg});
    }
    case 'reset-tls':
      delete project.modules[item].tls;
      break;
    case 'pick-folder':case 'pick-file':
      picker='modules.'+item+'.path';return send('pick',{folder:key==='pick-folder'});
    case 'pick-driver':
      picker=arg;return send('pick',{folder:false});
    case 'dependency': {
      const id=project.modules[arg].id, selected=project.modules[item].depends;
      if(selected.includes(id)) selected.splice(selected.indexOf(id),1);
      else selected.push(id);
      break;
    }
    case 'command':project.modules[item].commands.push([]);break;
    case 'drop-command':project.modules[item].commands.splice(+arg,1);break;
    case 'insert':insertRecord(arg);break;
    case 'delete':project[arg].splice(+idx,1);break;
    default:return;
  }
  remember();
  resetWizard();
  render();
  if(key.startsWith('add-')||key==='enable-eula') $('.nav-item.selected')?.scrollIntoView({block:'nearest'});
  if(design && list[page]?.kind==='license' && ['enable-eula','add-step','choose'].includes(key)){
    $('.step-settings').open=true;
    $('.inspector').scrollTop=0;
  }
  if(key==='insert') {
    const first=$(`[data-bind^="${arg}.${project[arg].length-1}."]`);
    first?.closest('.record,.system-record').scrollIntoView({block:'nearest'});
    first?.focus({preventScroll:true});
  }
}

document.addEventListener('mousedown',e=>{
  if(host?.mode!=='wizard' || !project.theme.chromeless || e.button!==0) return;
  if(project.theme.resizable && !host.maximized && e.target.closest('.resize-grip')){
    e.preventDefault();
    send('window-resize');
  } else if(e.target.closest('.drag-region')){
    e.preventDefault();
    if(e.detail===2) {
      if(project.theme.resizable) send('window-maximize');
    } else send('window-drag');
  }
});
document.addEventListener('click',e=>{
  const el=e.target.closest('[data-action]');
  if(!el || el.disabled || el.tagName==='INPUT') {
    if(menuOpen && !e.target.closest('.menu')) {menuOpen=false;$('.menu')?.remove();}
    return;
  }
  const [key,arg,idx]=el.dataset.action.split(':');
  if (preview || host.mode==='wizard') wizardAction(key,arg,el);
  else studioAction(key,arg,idx);
});
document.addEventListener('input',e=>{
  const el=e.target;
  if(el.id==='location') {
    if(canEditDirectory()) probeDirectory(el.value);
    else el.value=wiz.probe?.directory??wiz.directory;
    return;
  }
  if(el.id==='code' && tab==='script') {
    script=el.value;
    remember('code');
    updateLines();
    return;
  }
  if (el.hasAttribute('data-command')) {
    try {
      const args=JSON.parse(el.value);
      if (!Array.isArray(args) || !args.length || args.some(v=>typeof v!=='string')) throw Error();
      project.modules[item].commands[+el.dataset.command]=args;
      el.setCustomValidity('');
      remember('command:'+el.dataset.command);
    } catch {el.setCustomValidity('문자열 배열을 입력하세요. 예: ["cargo","build"]');}
    return;
  }
  const path=el.dataset.bind;
  if(el.id==='build-both' || path==='package_format' || path==='scope') {
    const invalid=$('.project-sheet input:invalid');
    if(invalid) {
      if(el.id==='build-both') el.checked=buildBoth;
      else el.value=project[path];
      return invalid.reportValidity();
    }
    if(el.id==='build-both') {
      buildBoth=el.checked;
      render();
      $('#build-both').focus({preventScroll:true});
      return;
    }
  }
  if(!path) return;
  const [obj,key]=ref(path);
  const value=el.dataset.lines==='args'?el.value.split('\n').filter(s=>s.trim()):
    el.dataset.lines==='paths'?el.value.split('\n').map(s=>s.trim()).filter(Boolean):
    el.dataset.list?el.value.split(',').map(s=>s.trim()).filter(Boolean):
    ['range','number'].includes(el.type)?Number(el.value):el.type==='checkbox'?el.checked:el.value;
  if(key==='scope' && value==='user' && (project.services?.length || project.drivers?.length)) {
    el.value=obj[key];
    return notice('서비스와 드라이버는 모든 사용자 범위에서만 배포할 수 있습니다. 현재 사용자로 변경하려면 먼저 서비스와 드라이버 항목을 삭제하세요.');
  }
  if (key==='kind') changeSource(obj,value);
  if(key==='start' && value==='disabled') obj.start_on_install=false;
  obj[key]=value;
  if(el.type==='range') el.nextElementSibling.textContent=value+' px';
  if(el.closest('.swatch')) {
    const group=el.closest('.swatch');
    if(el.type==='color') group.lastElementChild.value=value;
    else group.firstElementChild.value=color(value,palette[key]);
    const name=presetName(project.theme);
    $('#preset-name').textContent=name;
    document.querySelectorAll('.presets button').forEach((button,i)=>
      button.setAttribute('aria-pressed',String(presets[i].name===name)));
  }
  if(path==='app.name') $('.file').textContent=value;
  if(key==='url') $('#tls-policy').innerHTML=tlsPolicy(value);
  if(path.startsWith('shortcuts.')) $('[data-bind="autoupdate.executable"]').placeholder=restartHint();
  if(key==='name'&&tab==='modules') $('.nav-item.selected strong').textContent=value;
  if(key==='depends') {
    document.querySelectorAll('.dependency-list button').forEach(btn=>{
      const selected=value.includes(btn.textContent);
      btn.classList.toggle('on',selected);
      btn.querySelector('.i').outerHTML=icon(selected?'check':'plus');
    });
  }
  remember(path);
  if(path==='theme.backdrop'||path==='theme.chromeless'||path==='theme.resizable') {
    render();
    $(`[data-bind="${path}"]`)?.focus({preventScroll:true});
    return;
  }
  if(['kind','archive','package_format','scope','start'].includes(key)) return render();
  if(path==='app.id') {
    $('#package-issues').innerHTML=packageIssues().map(text=>info(text,true)).join('');
  }
  updatePreview();
});
document.addEventListener('change',e=>{
  if(e.target.dataset.action && ['checkbox','radio'].includes(e.target.type)) {
    const [key,arg]=e.target.dataset.action.split(':');
    wizardAction(key,arg,e.target);
  }
});
document.addEventListener('keydown',e=>{
  if(host?.mode==='wizard' && !project.theme.resizable && (e.key==='F11'||(e.altKey && e.key==='Enter'))) {
    e.preventDefault();
    return;
  }
  // A WebView reload loses edits and interrupts the one-time native IPC handshake.
  if(e.key==='F5'||(e.ctrlKey && e.key.toLowerCase()==='r')) e.preventDefault();
  if(!host || $('#prompt') || e.isComposing) return;
  if(e.key==='Escape') {
    if(preview || host.mode==='wizard') closeWindow();
    else if(menuOpen){menuOpen=false;$('.menu')?.remove();}
    else if(outputOpen){outputOpen=false;renderLog();}
    return;
  }
  if(host.mode!=='studio'||preview) return;
  const editor=e.target;
  if((e.key==='Tab'||e.key==='Enter') && editor.id==='code' && tab==='script' && !e.shiftKey) {
    e.preventDefault();
    const prev=editor.value.slice(0,editor.selectionStart).split('\n').at(-1);
    const indent=prev.match(/^\s*/)[0]+(prev.trimEnd().endsWith('{')?'  ':'');
    // insertText preserves the browser's native undo stack, including IME edits.
    document.execCommand('insertText',false,e.key==='Tab'?'  ':'\n'+indent);
    return;
  }
  const operation=e.ctrlKey?{o:'open',s:'save',z:e.shiftKey?'redo':'undo',y:'redo',b:'build'}[e.key.toLowerCase()]:
    {F5:'preview',F7:'validate'}[e.key];
  if(operation) {
    if(['redo','undo'].includes(operation)&&editor.matches('textarea,input[type=text]')) return;
    e.preventDefault();
    studioAction(operation);
  }
});
let drag=null;
document.addEventListener('dragstart',e=>{
  const row=e.target.closest('.nav-item');
  if(!row?.draggable) return;
  drag=+row.dataset.index;
  e.dataTransfer.effectAllowed='move';
  e.dataTransfer.setData('text/plain',String(drag));
});
document.addEventListener('dragover',e=>{
  const row=e.target.closest('.nav-item');
  if(row?.draggable && drag!==null) {
    e.preventDefault();
    $('.dropping')?.classList.remove('dropping');
    row.classList.add('dropping');
  }
});
document.addEventListener('drop',e=>{
  e.preventDefault();
  const row=e.target.closest('.nav-item');
  if(row && drag!==null && !$('input:invalid')) move(drag,+row.dataset.index);
});
document.addEventListener('dragend',()=>{
  drag=null;
  $('.dropping')?.classList.remove('dropping');
});
window.addEventListener('resize',()=>{
  updateCanvas();
  if($('#code')) syncEditor();
});

window.receive = data => {
  if(data.type==='init') {
    host=data;
    project=data.project;
    project.icon??='';
    project.theme={chromeless:false,resizable:true,backdrop:'none',background_image:'',image_fit:'contain',
      image_position:'auto',content_position:'right',...project.theme};
    assetCache.clear();
    assetRevision++;
    cacheAsset('icon',project.icon,data.icon_preview);
    cacheAsset('background',project.theme.background_image,data.background_preview);
    document.documentElement.dataset.studioTheme=host.mode==='studio' && data.studio_theme==='mint'?'mint':'ferris';
    project.theme.welcome_art??='package';
    project.settings??={};
    project.settings.files??=[];
    if(host.mode==='studio') {
      project.package_format??='exe';
      project.scope??='user';
      project.msi_ignore_script??=false;
      project.autoupdate={...autoUpdateDefaults,...project.autoupdate};
      host.machine=isMachine();
    }
    autoSources=iconInputs();
    document.documentElement.lang=host.mode==='wizard'?language():'ko';
    const partial=project.app.install_dir.replaceAll('/','\\');
    if (partial && host.directory?.endsWith(partial)) host.base=host.directory.slice(0,-partial.length);
    script=data.script||'';
    tab='design';
    page=item=position=zoom=0;
    preview=menuOpen=outputOpen=false;
    output=[];
    busy=lastEdit='';
    saved=snapshot();
    history=[saved];
    resetWizard();
    render();
  } else if(data.type==='window-state' && host.mode==='wizard') {
    // Don't rebuild the form or lose focus when Windows maximizes or restores.
    host.maximized=data.maximized;
    const grip=$('.resize-grip'), toggle=$('[data-action="window-maximize"]');
    if(grip) grip.hidden=host.maximized;
    if(toggle) {
      const [glyph,label]=maximizeControl();
      toggle.innerHTML=icon(glyph);
      toggle.title=label;
      toggle.setAttribute('aria-label',label);
    }
  } else if(data.type==='close') {
    closeWindow();
  } else if(data.type==='progress') {
    if(host.mode==='studio') return log(data.message);
    wiz.percent=Math.round(Math.max(0,Math.min(100,data.percent||0)));
    if(data.message && data.message!==wiz.events.at(-1)) wiz.events.push(data.message);
    if(wiz.events.length>100) wiz.events.shift();
    if($('#progress')) {
      $('#progress').innerHTML=renderProgress();
      $('.events').scrollTop=$('.events').scrollHeight;
    }
  } else if(data.type==='result') {
    if(data.action==='install') {
      if(data.ok) finishInstall(data.data?.desktop_shortcut);
      else {
        wiz.running=false;
        wiz.error=data.message||t('error');
        refreshWizard();
      }
    } else if(data.action==='finish' && host.mode==='wizard' && wiz.finishing) {
      if(data.ok) return send('quit');
      wiz.finishing=false;
      wiz.error=[t('shortcutFailed'),data.message].filter(Boolean).join('\n');
      refreshWizard();
      $('[data-action=skip-shortcut]').scrollIntoView({block:'end'});
      $('[data-action=desktop-shortcut]').focus({preventScroll:true});
    } else if(data.action==='detect') {
      detectionResult(data);
    } else if(data.action==='lock-directory') {
      lockedDirectory(data);
    } else if(data.action==='browse') {
      if(preview || !canEditDirectory()) return;
      if(data.ok && data.data) {
        $('#location').value=data.data;
        probeDirectory(data.data,true);
      }
      else if(!data.ok && data.message) return notice(data.message);
    } else if(data.action==='refresh-assets' && host.mode==='studio') {
      if(!data.ok || data.revision!==assetRevision) return;
      cacheAsset('icon',project.icon,data.data.icon_preview);
      cacheAsset('background',project.theme.background_image,data.data.background_preview);
      updatePreview();
      const row=$('[data-asset=icon]');
      if(row) row.outerHTML=iconSettings();
    } else if(data.action==='import-eula' && host.mode==='studio') {
      if(!data.ok) return notice(data.message);
      if(data.data) replaceLicense(data.data,true);
    } else if(data.action==='import-tls' && host.mode==='studio') {
      // A later selection, undo or project reload must not inherit a picker result.
      const request=tlsPicker, module=project.modules[item];
      tlsPicker=null;
      if(!request || preview || tab!=='modules' || request.module!==module ||
        module.kind==='local' || module.url!==request.url) return;
      if(!data.ok) return notice(data.message);
      const tls=data.data;
      if(!tls) return;
      if(tls.mode!==request.mode || !Array.isArray(tls.certificates) || !tls.certificates.length ||
        !tls.certificates.every(cert=>cert?.der && /^[0-9a-f]{64}$/.test(cert.sha256)))
        return notice('인증서 정보를 확인할 수 없습니다. 파일을 다시 선택하세요.');
      module.tls=tls;
      remember();
      render();
      $('.tls-settings').scrollIntoView({block:'nearest'});
      $(`[data-action="import-tls:${request.mode}"]`).focus({preventScroll:true});
    } else if(data.action==='pick-asset' && host.mode==='studio') {
      if(!data.ok) return data.message && notice(data.message);
      if(!data.data) return;
      const {kind,path,preview}=data.data;
      if(!['icon','background'].includes(kind) || typeof path!=='string' || !path) return;
      const src=assetPreview(preview);
      assetRevision++;
      if(kind==='icon') {
        project.icon=path;
        host.icon_preview=src;
      } else {
        project.theme.background_image=path;
        project.theme.backdrop='image';
        host.background_preview=src;
      }
      cacheAsset(kind,path,src);
      remember();
      resetWizard();
      render();
    } else if(data.action==='pick') {
      if(data.ok && data.data && picker) {
        const [obj,key]=ref(picker);
        obj[key]=data.data;
        remember();
        render();
      } else if(!data.ok && data.message) notice(data.message);
      picker='';
    } else if(host.mode==='studio') {
      if(['build','save'].includes(data.action)&&data.ok) saved=pending;
      if(data.action===busy) busy='';
      statusBar();
      if(data.message) log(data.message,data.ok?'ok':'error',!data.ok||data.action!=='save');
      if(data.action==='build' && data.ok && data.data) {
        const paired=data.data.exe && data.data.msi;
        const results=paired?[['EXE  ',data.data.exe],['MSI  ',data.data.msi]]:[['',data.data]];
        for(const [prefix,result] of results) {
          const trusted=result.signature?.trusted;
          const trust=typeof trusted==='boolean'?(trusted?' · 신뢰된 서명':' · Windows에서 신뢰하지 않는 서명'):'';
          if(result.output && !data.message?.includes(result.output)) log(prefix+result.output+trust,'ok',true);
          if(result.signature?.certificate_sha256) log(prefix+'서명 인증서 SHA-256  '+result.signature.certificate_sha256);
          if(result.sha256) log(prefix+'설치 파일 SHA-256  '+result.sha256);
        }
      }
    } else if(!data.ok && data.message) notice(data.message);
  }
};
send('ready');
