// Run with Playwright + Chromium from the repository root. IPC is in memory.
const assert=require('node:assert/strict');
const fs=require('node:fs');
const {chromium}=require('playwright');
const read=path=>fs.readFileSync(path,'utf8');
const html=read('ui/index.html').replace('<!--STYLE-->',()=>read('ui/studio.css'))
  .replace('/*SCRIPT*/',()=>read('ui/studio.js')
    .replace('/*WIZARD_TEXT*/{}',()=>read('ui/wizard-text.json'))
    .replace('/*FERRIS_WEBP*/',fs.readFileSync('ui/assets/ferris.webp').toString('base64'))
    .replace('/*THEME_PRESETS*/[]',()=>read('templates/themes.json'))
    .replace('/*STUDIO_MARK*/',()=>read('artwork/studio.svg')));
const source=JSON.parse(read('templates/installer.json'));
const project=structuredClone(source);
project.steps.splice(1,0,
  {kind:'license',title:'약관',body:'원문 약관',next:''},
  {kind:'custom',title:'안내',body:'기본 안내',next:''},
  {kind:'custom',title:'추가 안내',body:'추가 설명',next:''});
const unsafe='"><img src=x onerror=alert(1)>';
project.localization={translations:{
  en:{name:'English',base:'en',strings:{
    'app.description':'A small app', 'step.welcome.title':'Welcome to {name}', 'step.welcome.body':'{description}',
    'step.license.body':'Terms for {name}', 'step.license.next':'Agree & continue',
    'step.custom.1.title':'First page', 'step.custom.2.title':'Second page',
    'module.core.name':'Main package', 'module.core.description':'Main files',
    'step.review.next':'Install now', 'step.finish.title':'All done',
    'ui.next':'Next step', 'ui.cancel':'Cancel setup'
  }},
  fr:{name:'Français',base:'en',strings:{
    'step.welcome.title':'Bienvenue {name}', 'ui.chooseLanguage':'Langue de l’installation',
    'ui.next':'Suivant', 'ui.previous':'Retour', 'ui.installing':'Installation en cours'
  }},
  ja:{name:'日本語',base:'en',strings:{
    'step.welcome.title':unsafe, 'step.license.body':unsafe, 'ui.accept':unsafe, 'ui.license':unsafe,
    'ui.termsRead':unsafe, 'ui.next':unsafe, 'ui.cancel':unsafe, 'ui.chooseLanguage':unsafe,
    'ui.desktopShortcut':unsafe, 'ui.startup':unsafe, 'ui.restartApp':unsafe, 'ui.operation':unsafe, 'ui.rollbackTitle':unsafe, 'ui.acceptRollback':unsafe
  }}
}};
const maintenance={choices:['rollback'],action:'rollback',installed_version:'2.0.0',modules:['core']};

async function run(browser) {
  const page=await browser.newPage({viewport:{width:820,height:540}});
  page.setDefaultTimeout(4000);
  const errors=[];
  page.on('pageerror',error=>errors.push(error));
  await page.evaluate(()=>{
    window.messages=[];
    window.ipc={postMessage:msg=>window.messages.push(JSON.parse(msg))};
  });
  await page.setContent(html);
  const el=s=>page.locator(s);
  const receive=data=>page.evaluate(data=>window.receive(data),data);
  const init=(extra={})=>receive({type:'init',mode:'wizard',project,directory:'C:\\Apps\\My App',...extra});
  const last=()=>page.evaluate(()=>window.messages.at(-1));
  const button=action=>el('#wizard [data-action="'+action+'"]');
  const click=action=>button(action).click();
  const next=()=>click('next'), back=()=>click('previous');
  const title=()=>el('#wizard h1').textContent();
  const active=el('#wizard-language');
  const pick=lang=>active.selectOption(lang);
  const expectStep=async(current,total=project.steps.length)=>{
    const bar=el('.wizard footer .wizard-divider .step-progress[role=progressbar]');
    assert.equal(await bar.getAttribute('aria-valuenow'),String(current));
    assert.equal(await bar.getAttribute('aria-valuemax'),String(total));
    assert.equal(await el('.wizard header i,.wizard header [role=progressbar]').count(),0);
    assert.doesNotMatch(await el('.wizard header').innerText(),/\d+\s*\/\s*\d+/);
  };
  const frame=()=>page.evaluate(()=>['.wizard-main','.wizard header','.wizard section','.wizard footer'].map(selector=>{
    const {x,y,width,height}=document.querySelector(selector).getBoundingClientRect();
    return {x,y,width,height};
  }));
  const screen=async name=>{
    if(process.env.RSI_SCREENSHOT_DIR) await page.screenshot({path:process.env.RSI_SCREENSHOT_DIR+'/'+name+'.png'});
  };

  await init({language:'fr'});
  assert.equal(await title(),'Bienvenue My App');
  assert.match(await active.getAttribute('title'),/Langue de l’installation/);
  assert.equal(await active.inputValue(),'fr');
  await expectStep(1);
  assert.equal(await button('previous').count(),0);
  assert.equal(await button('next').textContent(),'Suivant');
  const initialFrame=await frame();
  await screen('languages-fr');
  await pick('ko');
  assert.equal(await button('next').textContent(),'다음');
  await screen('languages-ko');
  await pick('en');
  await expectStep(1);
  assert.deepEqual(await frame(),initialFrame);
  assert.deepEqual(await last(),{action:'language',language:'en'});
  assert.equal(await el('html').getAttribute('lang'),'en');
  assert.equal(await title(),'Welcome to My App');
  assert.equal(await el('.wizard section p').innerText(),'A small app');
  await next();
  await expectStep(2);
  assert.equal(await active.count(),0);
  assert.equal(await el('.license-text').innerText(),'Terms for My App');
  assert.equal(await button('next').isDisabled(),true);
  await click('agree-license');
  assert.equal(await button('next').textContent(),'Agree & continue');
  await back();
  await expectStep(1);
  assert.equal(await active.inputValue(),'en');
  await pick('fr');
  assert.equal(await title(),'Bienvenue My App');
  assert.match(await el('.wizard section p').innerText(),/구성 요소/);
  await next();
  assert.equal(await el('.license-text').innerText(),'원문 약관');
  assert.equal(await button('agree-license').isChecked(),false);
  await back();
  await pick('en');
  await next(); await click('agree-license'); await next();
  assert.equal(await title(),'First page');
  await next();
  assert.equal(await title(),'Second page');
  await next();
  assert.match(await el('.module-options').innerText(),/Main package[\s\S]*Main files/);
  await next(); await next();
  assert.match(await el('.review').innerText(),/Main package/);
  assert.equal(await button('next').innerText(),'Install now');
  await next();
  assert.equal((await last()).action,'install');
  assert.equal((await last()).language,'en');
  assert.equal((await last()).acceptLicense,true);
  await receive({type:'result',action:'install',ok:true});
  await expectStep(project.steps.length);
  assert.equal(await title(),'All done');

  // An explicit language suppresses the picker. Empty translations use the source.
  await init({language:'en',language_explicit:true});
  assert.equal(await title(),'Welcome to My App');
  assert.equal(await button('previous').count(),0);
  assert.equal(await active.count(),0);
  await init({project:source,language:'en',language_explicit:true});
  assert.equal(await button('next').innerText(),'Next');
  assert.match(await title(),/설치/);
  const automatic={...project,localization:{...project.localization,show_selector:false}};
  await init({project:automatic,language:'fr'});
  assert.equal(await title(),'Bienvenue My App');
  assert.equal(await active.count(),0);
  await next(); await click('agree-license'); await next(); await next(); await next(); await next();
  const directory='C:\\Apps\\Old';
  await el('#location').fill(directory);
  await page.waitForFunction(()=>window.messages.at(-1)?.action==='detect');
  await receive({type:'result',action:'detect',ok:true,data:{...maintenance,directory}});
  await next();
  await receive({type:'result',action:'lock-directory',ok:true,data:{...maintenance,directory,language:'en'}});
  assert.equal(await title(),'Existing installation found');
  assert.equal(await el('html').getAttribute('lang'),'en');

  // If a directory is the first step, a locale change must preserve its pending
  // detection. A stored language is preferred unless the user already chose one.
  const directoryFirst={...project,steps:project.steps.slice(-4)};
  for(const manual of [false,true]) {
    await init({project:directoryFirst,language:'ko'});
    await el('#location').fill(directory);
    await page.waitForFunction(()=>window.messages.at(-1)?.action==='detect');
    if(manual) await pick('fr');
    assert.equal(await el('#location').inputValue(),directory);
    assert.equal(await button('next').isDisabled(),true);
    await receive({type:'result',action:'detect',ok:true,data:{...maintenance,directory}});
    await next();
    assert.equal(await active.isDisabled(),true);
    await receive({type:'result',action:'lock-directory',ok:true,data:{...maintenance,directory,language:'en'}});
    assert.equal(await active.inputValue(),manual?'fr':'en');
    await expectStep(1,directoryFirst.steps.length+1);
    await pick('ko');
    await click('agree-rollback'); await next();
    await expectStep(2,directoryFirst.steps.length+1);
    assert.equal(await el('#location').inputValue(),directory);
    assert.ok(await el('#location').evaluate(el=>el.readOnly));
    assert.equal(await button('browse').count(),0);
  }

  // Even button labels, accessibility text and the rendered consent are plain text.
  await init({language:'ja',detection:maintenance});
  assert.equal(await title(),'Existing installation found');
  assert.ok((await active.getAttribute('title')).startsWith(unsafe));
  assert.equal(await button('next').textContent(),unsafe);
  assert.equal(await el('.mode-options').getAttribute('aria-label'),unsafe);
  assert.equal(await el('.rollback-warning strong').textContent(),unsafe);
  assert.equal(await el('#wizard img').count(),0);
  await click('agree-rollback');
  await pick('en');
  assert.equal(await button('agree-rollback').isChecked(),false);
  await init({language:'ja',language_explicit:true});
  assert.equal(await title(),unsafe);
  await next();
  assert.equal(await el('.license-text').getAttribute('aria-label'),unsafe);
  assert.equal(await el('.license-text').textContent(),unsafe);
  assert.equal(await el('#license-status').textContent(),unsafe);
  assert.equal(await el('#wizard img').count(),0);
  await init({language:'ja',detection:maintenance,project:{...project,steps:project.steps.slice(-3)}});
  await click('agree-rollback');
  await next(); await next();
  assert.equal((await last()).action,'install');
  await receive({type:'result',action:'install',ok:true,data:{desktop_shortcut:{name:unsafe},restart_app:true,
    startup:{executable:'App.exe',args:[unsafe]}}});
  assert.deepEqual(await el('.finish-options label').allInnerTexts(),[unsafe,unsafe,unsafe]);
  assert.equal(await button('startup').getAttribute('aria-description'),'App.exe '+JSON.stringify(unsafe));
  assert.equal(await el('#wizard img').count(),0);

  // If the license comes first, switching the language requires fresh consent.
  await init({language:'en',project:{...project,steps:project.steps.slice(1)}});
  await click('agree-license');
  await pick('ko');
  assert.equal(await button('agree-license').isChecked(),false);
  assert.equal(await button('next').isDisabled(),true);
  assert.equal(await el('.license-text').innerText(),'원문 약관');

  // The header keeps its size even in a small window, with long locale names.
  const translations={};
  for(const tag of ['ar','de','es','fr','it','ja','nl','pt-BR','th','vi','zh-CN','zh-TW']) {
    translations[tag]={name:new Intl.DisplayNames([tag],{type:'language'}).of(tag),base:'en',strings:{}};
  }
  await page.setViewportSize({width:640,height:420});
  translations['zh-CN'].name='中文（简体，中国大陆）';
  const compact={...source,localization:{translations},
    theme:{...source.theme,layout:'poster',backdrop:'ferris',chromeless:true}};
  await init({language:'zh-TW',project:compact});
  assert.equal(await active.inputValue(),'zh-TW');
  assert.equal(await active.locator('option').count(),13);
  const compactFrame=await frame();
  assert.ok(await active.evaluate(input=>{
    const rect=input.getBoundingClientRect();
    return rect.right<=innerWidth && rect.top>=document.querySelector('.window-tools').getBoundingClientRect().bottom;
  }));
  await active.press('ArrowUp');
  assert.equal(await active.inputValue(),'zh-CN');
  assert.equal(await el('html').getAttribute('lang'),'zh-CN');
  assert.deepEqual(await frame(),compactFrame);
  await screen('languages-compact');
  await init({language:'ko',project:compact,detection:maintenance});
  const rollbackFrame=await frame();
  await pick('fr');
  assert.deepEqual(await frame(),rollbackFrame);
  await expectStep(1,compact.steps.length+1);
  assert.equal(await button('next').isDisabled(),true);
  await click('agree-rollback');
  assert.equal(await button('next').isEnabled(),true);
  await screen('languages-rollback');

  // Preview should not mutate the project or save the preview language.
  await page.setViewportSize({width:1376,height:860});
  const studio={mode:'studio',root:'C:\\Demo',script:'',eula_templates:{ko:'약관',en:'Terms'}};
  for(const [display_language,expected] of [['FR-ca','fr'],['de-DE','en'],['ko-KR','ko']]) {
    await init({...studio,display_language});
    await el('[data-action=preview]').click();
    assert.equal(await active.inputValue(),expected);
    await click('cancel');
  }
  await init({...studio,display_language:'fr-CA',
    project:{...project,localization:{...project.localization,auto_detect:false}}});
  await el('[data-action=preview]').click();
  assert.equal(await active.inputValue(),'ko');
  await click('cancel');
  await init(studio);
  const before=await page.evaluate(()=>snapshot());
  await page.evaluate(()=>{preview=true;resetWizard('en');render()});
  assert.equal(await title(),'Welcome to My App');
  await click('cancel');
  assert.equal(await page.evaluate(()=>snapshot()),before);
  assert.equal(await el('html').getAttribute('lang'),'ko');
  assert.deepEqual(errors,[]);
}
(async()=>{
  const browser=await chromium.launch();
  try {await run(browser);console.log('Multilingual wizard tests passed');}
  finally {await browser.close();}
})().catch(error=>{console.error(error);process.exitCode=1;});
