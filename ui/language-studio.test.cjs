// Run from the repository root with Playwright + Chromium installed.
// Translation files are passed through a mock host without touching the project.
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
const project=JSON.parse(read('templates/installer.json'));
const language_templates={ko:structuredClone(project),en:{
  app:{description:'Choose the components and installation folder.'},
  steps:JSON.parse(read('templates/steps.en.json')),
  modules:[{id:'core',name:'Application',description:'Required application files'}]
}};
project.steps.splice(1,0,{kind:'license',title:'약관',body:'원문 약관',next:''},
  {kind:'custom',title:'먼저',body:'1',next:''},{kind:'custom',title:'나중',body:'2',next:''});
const eula_templates={ko:'원문 약관',en:'English terms'};
async function run(browser){
  const page=await browser.newPage({viewport:{width:1280,height:820}});
  const errors=[];
  page.on('pageerror',e=>{errors.push(e);console.error(e)});
  page.setDefaultTimeout(3000);
  await page.evaluate(()=>{
    window.sent=[];
    window.ipc={postMessage:value=>sent.push(JSON.parse(value))};
  });
  await page.setContent(html);
  const $=selector=>page.locator(selector);
  const click=action=>$('[data-action="'+action+'"]').click();
  const input=key=>$('[data-translation="'+key+'"]');
  const receive=data=>page.evaluate(data=>window.receive(data),data);
  const response=(action,data)=>receive({type:'result',action,ok:true,data});
  const last=()=>page.evaluate(()=>sent.at(-1));
  const confirm=async()=>{
    await $('#prompt button[value=ok]').click();
    await $('#prompt').waitFor({state:'detached'});
  };
  const screenshot=name=>process.env.RSI_SCREENSHOT_DIR?page.screenshot({path:process.env.RSI_SCREENSHOT_DIR+'/'+name+'.png'}):null;
  const save=async()=>{
    await click('save');
    const {project}=await last();
    await response('save');
    return project;
  };
  const init=project=>receive({type:'init',mode:'studio',root:'C:\\App',script:'',project,eula_templates,language_templates});
  await init(project);
  await click('tab:translations');
  assert.ok(await $('.language-empty').isVisible());
  await click('create-language');
  assert.equal(await $('#language-code').inputValue(),'en');
  assert.equal(await $('#language-name').inputValue(),'English');
  await confirm();
  await input('step.welcome.title').fill('Welcome to {name}');
  await input('step.welcome.body').fill('Select Next to continue.');
  await input('app.description').fill('Application installer');
  await screenshot('translation-editor');
  await input('step.custom.1.title').fill('Earlier');
  await input('step.custom.2.title').fill('Later');
  await input('module.core.name').fill('Core module');
  await click('translated-terms');
  assert.equal(await input('step.license.body').inputValue(),eula_templates.en);
  await screenshot('translation-terms');
  await $('#translation-missing').check();
  assert.equal(await input('step.welcome.body').isVisible(),false);
  assert.equal(await input('step.review.body').isVisible(),true);
  await $('#translation-missing').uncheck();
  await $('#translation-search').fill('core');
  assert.equal(await input('module.core.name').isVisible(),true);
  assert.equal(await input('step.welcome.body').isVisible(),false);
  await $('#translation-search').fill('');
  await $('#translation-group').selectOption('ui');
  assert.equal(await input('ui.next').getAttribute('placeholder'),'Next');
  await input('ui.next').fill('Continue');
  await click('preview-language');
  assert.equal(await $('#wizard-language').count(),0);
  assert.equal(await $('.wizard h1').innerText(),'Welcome to My App');
  assert.equal(await $('[data-action=next]').innerText(),'Continue');
  await click('next');
  assert.match(await $('.wizard section').innerText(),/English terms/);
  await page.keyboard.press('Escape');
  assert.equal(await $('#translation-group').inputValue(),'ui');
  assert.equal(await input('ui.next').inputValue(),'Continue');
  await page.keyboard.press('F5');
  await $('#wizard-language').selectOption('en');
  assert.equal(await $('.wizard h1').innerText(),'Welcome to My App');
  await page.keyboard.press('Escape');
  assert.match(await $('#language-hint').innerText(),/Windows 표시 언어 → 영어 → 첫 언어/);
  assert.equal(await $('[data-bind="localization.show_selector"]').getAttribute('aria-label'),'첫 화면 언어 드롭다운');
  await $('[data-bind="localization.auto_detect"]').uncheck();
  assert.match(await $('#language-hint').innerText(),/목록의 첫 언어를 사용/);
  await $('[data-bind="localization.show_selector"]').uncheck();
  await page.keyboard.press('F5');
  assert.equal(await $('#wizard-language').count(),0);
  assert.equal(await $('.wizard h1').innerText(),'My App 설치를 시작합니다');
  await page.keyboard.press('Escape');
  const saved=await save();
  assert.equal(saved.localization.auto_detect,false);
  assert.equal(saved.localization.show_selector,false);
  assert.equal(saved.wizard_language,'ko');
  assert.deepEqual(saved.steps,project.steps);
  await click('export-language');
  const {translation}=await last();
  assert.equal(translation.language,'en');
  assert.equal(translation.source['step.welcome.title'],project.steps[0].title);
  assert.equal(translation.strings['step.welcome.title'],'Welcome to {name}');
  await click('tab:project');
  await $('[data-bind=wizard_language]').selectOption('en');
  assert.equal(await $('[data-bind=wizard_language]').inputValue(),'ko');
  await confirm();
  await click('manage-languages');
  await click('add-language');
  await $('#language-code').fill('en');
  await $('#prompt button[value=ok]').click();
  assert.equal(await $('#language-code').evaluate(el=>el.checkValidity()),false);
  await $('#language-code').fill('fr-CA');
  await $('#language-name').fill('Français (Canada)');
  await screenshot('translation-dialog');
  await confirm();
  await input('step.welcome.title').fill('Bienvenue');
  await click('delete-language');
  await confirm();
  await click('undo');
  await click('language:fr-CA');
  assert.equal(await input('step.welcome.title').inputValue(),'Bienvenue');
  await click('import-language');
  assert.equal((await last()).action,'import-language');
  await response('import-language',{language:'ja',name:'日本語',base:'en',strings:{'step.welcome.title':'ようこそ','ui.next':'次へ'}});
  assert.equal(await input('step.welcome.title').inputValue(),'ようこそ');
  await page.setViewportSize({width:920,height:600});
  await screenshot('translation-compact');
  assert.ok(await $('.translation-editor').evaluate(el=>el.scrollWidth<=el.clientWidth));
  await click('import-language');
  await response('import-language',{language:'ja',name:'日本語',base:'en',strings:{'step.welcome.title':'変更'}});
  await $('#prompt button[value=cancel]').click();
  assert.equal(await input('step.welcome.title').inputValue(),'ようこそ');
  await click('import-language');
  await response('import-language',{language:'de',name:'Deutsch',base:'en',strings:{'step.obsolete.body':'invalid'}});
  assert.match(await $('#prompt').innerText(),/step\.obsolete/);
  await confirm();
  await click('tab:design');
  await click('choose:2');
  await click('down');
  let stored=await save();
  assert.equal(stored.localization.translations.en.strings['step.custom.1.title'],'Later');
  await click('remove');
  await click('tab:modules');
  await $('[data-bind="modules.0.id"]').fill('app.core');
  stored=await save();
  const en=stored.localization.translations.en;
  assert.equal(en.strings['step.custom.2.title'],undefined);
  assert.equal(en.strings['module.core.name'],undefined);
  assert.equal(en.strings['module.app.core.name'],'Core module');
  await init(stored);
  await click('tab:translations');
  await click('language:en');
  assert.equal(await input('step.custom.1.title').inputValue(),'Later');
  const fresh=structuredClone(project);
  fresh.steps[0].body='직접 작성한 환영 문구';
  fresh.steps[1].body='직접 작성한 약관';
  await init(fresh);
  await click('tab:translations');
  await click('add-language');
  await confirm();
  await input('app.description').fill('Keep this translation');
  await click('fill-language');
  await confirm();
  assert.equal(await input('app.description').inputValue(),'Keep this translation');
  assert.equal(await input('step.welcome.title').inputValue(),language_templates.en.steps[0].title);
  assert.equal(await input('step.welcome.body').inputValue(),'');
  assert.equal(await input('step.license.body').inputValue(),'');
  assert.equal(await input('module.core.name').inputValue(),'Application');
  await click('undo');
  assert.equal(await input('step.welcome.title').inputValue(),'');
  assert.deepEqual(errors,[]);
}
(async()=>{
  const browser=await chromium.launch();
  try {await run(browser);console.log('Studio language authoring tests passed');}
  finally {await browser.close();}
})().catch(e=>{console.error(e);process.exitCode=1});
