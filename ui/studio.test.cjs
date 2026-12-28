// Run from the repository root with Playwright + Chromium installed.
// This uses only local assets, an in-memory IPC mock and the shipped template.
const fs = require('node:fs');
const assert = require('node:assert/strict');
const {chromium} = require('playwright');
const project = JSON.parse(fs.readFileSync('templates/installer.json','utf8'));
const script = fs.readFileSync('templates/hooks.js','utf8');
const read = file => fs.readFileSync('ui/'+file,'utf8');
const art = fs.readFileSync('ui/assets/ferris.webp').toString('base64');
const themes = fs.readFileSync('templates/themes.json','utf8');
const eula_templates=Object.fromEntries(['ko','en'].map(lang=>[lang,
  fs.readFileSync('templates/eula.'+lang+'.txt','utf8').replace(/\r\n?/g,'\n').trimEnd()]));
const studioIcon='data:image/png;base64,'+fs.readFileSync('artwork/studio.png').toString('base64');
const html = read('index.html').replace('<!--STYLE-->',()=>read('studio.css'))
  .replace('/*SCRIPT*/',()=>read('studio.js').replace('/*WIZARD_TEXT*/{}',read('wizard-text.json')).replace('/*FERRIS_WEBP*/',art).replace('/*THEME_PRESETS*/[]',themes)
    .replace('/*STUDIO_MARK*/',fs.readFileSync('artwork/studio.svg','utf8')));

// Set RSI_TEST_CLI to a built rsi.exe for a native serialization check. No
// packages are built or installed, and the fixture contains no signing keys.
function checkAutoUpdateCLI(saved,rule) {
  const cli=process.env.RSI_TEST_CLI;
  if(!cli) return;
  const {execFileSync}=require('node:child_process');
  const {join,resolve}=require('node:path');
  const root=fs.mkdtempSync(join(require('node:os').tmpdir(),'rsi-studio-'));
  const payload=join(root,'payload');
  const run=(action,input)=>JSON.parse(execFileSync(resolve(cli),['--json',action,root],{input,encoding:'utf8'}));
  try {
    fs.mkdirSync(payload);
    fs.writeFileSync(join(payload,'README.txt'),'Studio');
    fs.writeFileSync(join(root,'hooks.js'),script);
    fs.writeFileSync(join(root,'installer.json'),JSON.stringify(saved));
    assert.deepEqual(run('get').autoupdate,saved.autoupdate);
    assert.equal(run('apply','{"theme":{"resizable":false}}').theme.resizable,false);
    assert.equal(run('get').theme.resizable,false);
    assert.equal(run('apply','{"theme":{"resizable":null}}').theme.resizable,true);
    assert.equal(run('apply','{"autoupdate":null}').autoupdate.timeout_secs,15);
    const updated=run('apply',JSON.stringify({autoupdate:saved.autoupdate}));
    assert.deepEqual(updated.autoupdate,saved.autoupdate);
    assert.deepEqual(run('get').autoupdate,saved.autoupdate);
    assert.deepEqual(run('apply',JSON.stringify({migrations:[rule]})).migrations,[rule]);
    assert.deepEqual(run('get').migrations,[rule]);
    assert.equal(run('apply','{"migrations":null}').migrations,undefined);
    console.log('Studio to CLI migration, autoupdate and resizable round trips passed');
  } finally {
    for(const name of ['installer.json','hooks.js','payload/README.txt']) fs.rmSync(join(root,name),{force:true});
    fs.rmdirSync(payload);
    fs.rmdirSync(root);
  }
}

async function run(browser) {
  const page = await browser.newPage({viewport:{width:1376,height:860}});
  const errors = [];
  page.on('pageerror',e=>{errors.push(e);console.error(e)});
  page.on('console',e=>{if(e.type()==='error') console.error(e.text())});
  page.setDefaultTimeout(3500);
  await page.evaluate(()=>{
    window.messages=[];
    window.ipc={postMessage:value=>messages.push(JSON.parse(value))};
  });
  await page.setContent(html);
  const receive = data=>page.evaluate(data=>window.receive(data),data);
  const init = (mode,extra={})=>receive({type:'init',mode,project,script,icon_preview:studioIcon,eula_templates,
    root:'C:\\Projects\\My App',directory:'C:\\Programs\\My App',...extra});
  const last=()=>page.evaluate(()=>messages.at(-1));
  const btn=action=>page.locator(`[data-action="${action}"]`);
  const click=action=>btn(action).click();
  const closeLog=()=>page.locator('.log-panel [data-action=log]').click();
  const bind=path=>page.locator(`[data-bind="${path}"]`);
  const fresh={installed_version:null,action:'install',choices:['install'],warning:null,modules:['core']};
  const detected=(directory,detection=fresh)=>receive({type:'result',action:'detect',ok:true,data:{...detection,directory}});
  const screenshot=async (name,clip)=>{
    if(process.env.RSI_SCREENSHOT_DIR) await page.screenshot({path:process.env.RSI_SCREENSHOT_DIR+'/'+name+'.png',clip});
  };
  assert.deepEqual(await last(),{action:'ready'});
  await init('studio');
  const catalog=JSON.parse(themes);
  assert.deepEqual(project.theme,catalog[0].theme);
  assert.equal(await page.locator('.presets button').count(),catalog.length);
  const assertArt=async (kind)=>{
    assert.equal(await page.locator('.wizard .courier').count(),Number(kind==='ferris'));
    assert.equal(await page.locator('.wizard .art').count(),Number(kind==='package'));
  };
  await assertArt('ferris');
  // Decoding also checks the real CSP, data URI and alpha channel of the embedded portrait.
  assert.deepEqual(await page.evaluate(async()=>{
    const img=new Image();
    img.src=getComputedStyle(document.querySelector('.courier')).backgroundImage.slice(5,-2);
    await img.decode();
    const canvas=document.createElement('canvas');
    canvas.width=canvas.height=24;
    const ctx=canvas.getContext('2d');
    ctx.drawImage(img,0,0,24,24);
    return [img.width,img.height,ctx.getImageData(0,0,1,1).data[3]<40,ctx.getImageData(12,12,1,1).data[3]>200];
  }),[1024,1536,true,true]);
  await screenshot('studio');
  const sidebar=()=>page.locator('.wizard>aside').evaluate(a=>a.getBoundingClientRect().width);
  const side=await sidebar();
  for(let index=1; index<project.steps.length; index++){
    await click('choose:'+index);
    assert.equal(await sidebar(),side,'sidebar width changed at '+project.steps[index].kind);
  }
  await click('choose:0');
  const grip=page.locator('.resize-grip');
  assert.equal(await grip.count(),0);
  assert(await bind('theme.resizable').isChecked());
  await bind('theme.resizable').uncheck();
  assert.equal(await page.locator('.window-caption .caption-actions.fixed').count(),1);
  await click('undo');
  assert(await bind('theme.resizable').isChecked());
  await click('layout:poster');
  await bind('theme.chromeless').check();
  assert.equal(await page.locator('.preview-frame .window-caption').count(),0);
  assert.equal(await page.locator('.wizard.poster .backdrop.builtin').count(),1);
  assert.equal(await bind('theme.welcome_art').count(),0);
  await page.locator('.step-settings > summary').click();
  await screenshot('studio-poster');
  assert(await grip.isVisible());
  assert.equal(await grip.evaluate(g=>getComputedStyle(g).cursor),'default');
  await bind('theme.resizable').uncheck();
  assert.equal(await grip.count(),0);
  assert.equal(await btn('window-maximize').count(),0);
  await screenshot('studio-fixed');
  await bind('theme.content_position').selectOption('left');
  assert.equal(await page.locator('.wizard.content-left').count(),1);
  await bind('theme.image_fit').selectOption('cover');
  await bind('theme.image_position').selectOption('center');
  assert.equal(await page.locator('.backdrop.cover.pos-center').count(),1);
  await click('pick-asset:background');
  assert.deepEqual(await last(),{action:'pick-asset',kind:'background'});
  const picked=kind=>receive({type:'result',action:'pick-asset',ok:true,data:{kind,path:'assets/'+kind+'.png',preview:studioIcon}});
  await picked('background');
  assert.equal(await page.locator('.backdrop.custom').count(),1);
  assert(await page.locator('.backdrop').evaluate(e=>getComputedStyle(e).backgroundImage.startsWith('url("data:image/png;base64,')));
  await click('clear-asset:background');
  assert.equal(await page.locator('.backdrop').count(),0);
  await click('undo');
  assert.equal(await page.locator('.backdrop.custom').count(),1);
  await click('tab:project');
  await click('section:app-settings');
  await click('pick-asset:icon');
  assert.deepEqual(await last(),{action:'pick-asset',kind:'icon'});
  await picked('icon');
  assert.equal(await page.locator('[data-asset=icon] img').count(),1);
  await screenshot('project-icon');
  await click('save');
  const authored=(await last()).project;
  assert.equal(authored.theme.background_image,'assets/background.png');
  assert.equal(authored.theme.chromeless,true);
  assert.equal(authored.theme.resizable,false);
  assert.equal(authored.icon,'assets/icon.png');
  assert(!JSON.stringify(authored).includes('base64'));
  await receive({type:'result',action:'save',ok:true});
  await click('clear-asset:icon');
  const refresh=await last();
  assert.equal(refresh.action,'refresh-assets');
  await receive({type:'result',action:'refresh-assets',revision:refresh.revision,ok:true,data:{icon_preview:studioIcon,background_preview:studioIcon}});
  assert(await btn('clear-asset:icon').isDisabled());
  await init('studio');
  await page.setViewportSize({width:1024,height:650});
  await screenshot('small');
  await page.setViewportSize({width:1376,height:860});
  await click('studio-theme');
  assert.deepEqual(await last(),{action:'studio-theme',theme:'mint'});
  assert.equal(await page.locator('#dirty').textContent(),'');
  assert.equal(await btn('undo').isDisabled(),true);
  await assertArt('ferris');
  await click('preset:1');
  await assertArt('package');
  assert.equal(await bind('theme.welcome_art').inputValue(),'package');
  assert.equal(await page.locator('.wizard').evaluate(w=>w.style.getPropertyValue('--accent')),'#355DF3');
  await screenshot('classic');
  await click('preset:2');
  await click('save');
  assert.deepEqual((await last()).project.theme,catalog[2].theme);
  await receive({type:'result',action:'save',ok:true});
  await click('studio-theme');
  assert.deepEqual(await last(),{action:'studio-theme',theme:'ferris'});
  assert.equal(await page.locator('#dirty').textContent(),'');
  await bind('theme.welcome_art').selectOption('none');
  await assertArt('none');
  await bind('theme.welcome_art').selectOption('ferris');
  await assertArt('ferris');
  await click('preset:0');
  await click('preview');
  await assertArt('ferris');
  await click('next');
  await assertArt('package');
  await page.keyboard.press('Escape');
  await init('studio');
  await bind('steps.0.title').fill('보안 테스트 <img src=x> {name}');
  assert.equal(await page.locator('.wizard h1').textContent(),'보안 테스트 <img src=x> '+project.app.name);
  assert.equal(await page.locator('img').count(),0);
  await click('undo');
  await click('preset:4');
  await click('layout:top');
  await click('menu');
  await click('add-step:license');
  await bind('steps.1.body').fill('사용 약관입니다.');
  await screenshot('license');
  await click('save');
  const msg=await last();
  assert.equal(msg.project.theme.layout,'top');
  assert.equal(msg.project.steps[1].kind,'license');
  await receive({type:'result',action:'save',ok:true,message:'저장 완료'});
  await click('tab:modules');
  await click('add-module');
  await click('dependency:0');
  assert.equal(await bind('modules.1.depends').inputValue(),'core');
  await click('dependency:0');
  await bind('modules.1.kind').selectOption('build');
  await bind('modules.1.url').fill('https://example.invalid/source.zip');
  await screenshot('modules');
  await click('tab:project');
  await click('insert:registry');
  assert.match(await page.locator('#system .hint').innerText(),/값이 같으면 그대로 두고/);
  await bind('registry.0.value').fill('Test');
  assert.equal(await bind('registry.0.preserve').isChecked(),false);
  await bind('registry.0.preserve').check();
  await bind('settings.files').fill('config/settings.json\n\n  config/first,last.ini  ');
  await click('section:system');
  await screenshot('settings');
  await click('tab:script');
  await click('hook:migrateSettings');
  await click('hook:beforeUninstall');
  await screenshot('script');
  const code=page.locator('#code');
  await code.press('Control+End');
  await code.press('Enter');
  await page.keyboard.insertText('// <script> 표시 테스트');
  assert.equal(await page.locator('#ink script').count(),0);
  assert.equal(await page.locator('#ink .tok-comment').last().textContent(),'// <script> 표시 테스트');
  await click('validate');
  const draft=await last();
  assert.equal(draft.project.modules[1].kind,'build');
  assert.equal(draft.project.registry[0].value,'Test');
  assert.equal(draft.project.registry[0].preserve,true);
  assert.deepEqual(draft.project.settings.files,['config/settings.json','config/first,last.ini']);
  assert.ok(draft.script.includes('function migrateSettings(ctx)'));
  assert.ok(draft.script.includes('function beforeUninstall'));
  await receive({type:'result',action:'validate',ok:false,message:'검증 실패'});
  await click('tab:design');
  await click('preview');
  await click('next');
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-license');
  await click('next');
  await click('next');
  await click('next');
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-build');
  await click('next');
  await page.waitForSelector('.success');
  await click('next');
  assert.equal((await last()).action,'validate');
  await page.setViewportSize({width:820,height:540});
  const poster=structuredClone(project);
  Object.assign(poster.theme,{layout:'poster',backdrop:'ferris',chromeless:true});
  const studioSetup=JSON.parse(fs.readFileSync('examples/studio/installer.json','utf8'));
  // Step and installation progress share the same divider above the footer
  // controls. Each track keeps a full hit-free area even at 0% completion.
  const assertProgress=async(step,total,percent=0)=>{
    const view=await page.locator('#wizard .wizard footer .wizard-divider').evaluate(divider=>{
      const wizard=divider.closest('.wizard'), header=wizard.querySelector('header');
      const bars=['.step-progress','.install-progress'].map(selector=>divider.querySelector(selector));
      const rects=bars.map(bar=>bar.getBoundingClientRect());
      const topButton=Math.min(...[...divider.closest('footer').querySelectorAll('button,label')].map(b=>b.getBoundingClientRect().top));
      return {
        headerProgress:!!header?.querySelector('i,[role=progressbar]')||/\d+\s*\/\s*\d+/.test(header?.innerText||''),
        tracks:bars.map(bar=>[bar.getAttribute('role'),bar.getAttribute('aria-valuenow'),bar.getAttribute('aria-valuemax')]),
        widths:bars.map(bar=>parseFloat(bar.querySelector('i').style.width)),
        visible:rects.every(r=>r.width>0 && r.height>0 && r.left>=0 && r.right<=innerWidth+1 &&
          r.top>=0 && r.bottom<=Math.min(topButton,innerHeight)+1),
        overlaid:['x','y','width','height'].every(key=>Math.abs(rects[0][key]-rects[1][key])<.1)
      };
    });
    assert.equal(view.headerProgress,false);
    assert.equal(view.visible,true);
    assert.equal(view.overlaid,true);
    assert.deepEqual(view.tracks,[['progressbar',String(step),String(total)],['progressbar',String(percent),'100']]);
    assert.ok(Math.abs(view.widths[0]-100*step/total)<=.51);
    assert.equal(view.widths[1],percent);
  };
  await init('wizard',{project:studioSetup,detection:fresh});
  await assertProgress(1,studioSetup.steps.length);
  assert.equal(await page.locator('.wizard.poster.chromeless .backdrop.builtin').count(),1);
  const controls=page.locator('.window-actions');
  const assertGrip=async()=>{
    assert(await grip.evaluate(g=>{
      const r=g.getBoundingClientRect();
      const next=document.querySelector('[data-action=next]').getBoundingClientRect();
      return r.width>=24 && r.height>=24 && r.right===innerWidth && r.bottom===innerHeight
        && (next.right<=r.left || next.bottom<=r.top) && getComputedStyle(g).cursor==='nwse-resize'
        && document.elementFromPoint(innerWidth-10,innerHeight-10)===g;
    }));
  };
  const assertGroup=async count=>{
    assert.equal(await controls.locator('button').count(),count);
    assert(await controls.evaluate(group=>{
      const buttons=[...group.children];
      const bounds=group.getBoundingClientRect();
      return getComputedStyle(group).backgroundColor!=='rgba(0, 0, 0, 0)' &&
        buttons.every((btn,i)=>{
          const r=btn.getBoundingClientRect();
          return getComputedStyle(btn).borderRadius==='0px' && r.top===bounds.top && r.bottom===bounds.bottom
            && r.left===(i?buttons[i-1].getBoundingClientRect().right:bounds.left);
        }) && buttons.at(-1).getBoundingClientRect().right===bounds.right;
    }));
  };
  await assertGroup(3);
  await assertGrip();
  await screenshot('studio-setup');
  const topRight={x:672,y:0,width:148,height:44};
  await screenshot('controls-resizable',topRight);
  const corner={x:660,y:446,width:160,height:94};
  await screenshot('grip',corner);
  const resizeCount=()=>page.evaluate(()=>messages.filter(m=>m.action==='window-resize').length);
  const normal=await grip.evaluate(g=>getComputedStyle(g).color);
  await grip.hover();
  assert.notEqual(await grip.evaluate(g=>getComputedStyle(g).color),normal);
  await screenshot('grip-hover',corner);
  await grip.dispatchEvent('mousedown',{button:2});
  assert.equal(await resizeCount(),0);
  await page.mouse.down();
  assert.deepEqual(await last(),{action:'window-resize'});
  await page.mouse.up();
  await btn('window-maximize').focus();
  await receive({type:'window-state',maximized:true});
  assert(await grip.isHidden());
  assert.equal(await btn('window-maximize').getAttribute('title'),'이전 크기로 복원');
  assert(await btn('window-maximize').evaluate(b=>b===document.activeElement));
  await grip.dispatchEvent('mousedown',{button:0});
  assert.equal(await resizeCount(),1);
  await click('next');
  assert(await grip.isHidden());
  await receive({type:'window-state',maximized:false});
  assert.equal(await btn('window-maximize').getAttribute('title'),'최대화');
  await assertGrip();
  await page.mouse.move(10,100);
  const fixed=structuredClone(studioSetup);
  fixed.theme.resizable=false;
  await init('wizard',{project:fixed,detection:fresh});
  await assertGroup(2);
  assert.equal(await grip.count(),0);
  assert.equal(await btn('window-maximize').count(),0);
  await screenshot('fixed-setup');
  await screenshot('controls-fixed',topRight);
  await click('window-minimize');
  assert.equal((await last()).action,'window-minimize');
  const maximizeCount=()=>page.evaluate(()=>messages.filter(m=>m.action==='window-maximize').length);
  const before=await maximizeCount();
  await page.locator('.drag-region').dblclick();
  assert.equal((await last()).action,'window-drag');
  assert.equal(await maximizeCount(),before);
  const fullscreenBlocked=()=>page.evaluate(()=>['F11','Enter'].every(key=>
    !document.dispatchEvent(new KeyboardEvent('keydown',{key,altKey:key==='Enter',cancelable:true}))));
  assert(await fullscreenBlocked());
  await click('next');
  await assertGroup(2);
  await click('window-close');
  assert.equal((await last()).action,'quit');
  fixed.theme.chromeless=false;
  await init('wizard',{project:fixed,detection:fresh});
  assert.equal(await controls.count(),0);
  assert.equal(await grip.count(),0);
  assert(await fullscreenBlocked());
  for(const layout of ['top','sidebar','minimal']){
    for(const resizable of [true,false]){
      const sample=structuredClone(project);
      Object.assign(sample.theme,{layout,resizable,chromeless:true});
      await init('wizard',{project:sample,detection:fresh});
      await assertGroup(resizable?3:2);
      if(resizable) await assertGrip();
      else assert.equal(await grip.count(),0);
      const group=await controls.boundingBox();
      const label=await page.locator(layout==='top'?'.wizard>aside .version':'.wizard section h1').boundingBox();
      assert(label.x+label.width<=group.x||label.y>=group.y+group.height);
      await assertProgress(1,sample.steps.length);
      await btn('window-close').hover();
      assert.equal(await btn('window-close').evaluate(b=>getComputedStyle(b).backgroundColor),'rgb(196, 43, 28)');
      assert.equal(await btn('window-minimize').evaluate(b=>getComputedStyle(b).backgroundColor),'rgba(0, 0, 0, 0)');
    }
  }
  await page.mouse.move(10,100);
  delete poster.theme.resizable; // Older projects remain resizable.
  await init('wizard',{project:poster,detection:fresh,maximized:true});
  assert(await grip.isHidden());
  await init('wizard',{project:poster,detection:fresh});
  await assertGroup(3);
  await screenshot('poster');
  await click('window-minimize');
  assert.equal((await last()).action,'window-minimize');
  await click('window-maximize');
  assert.equal((await last()).action,'window-maximize');
  await page.locator('.drag-region').click();
  assert.equal((await last()).action,'window-drag');
  await page.locator('.drag-region').dblclick();
  assert.equal((await last()).action,'window-maximize');
  await click('window-close');
  assert.equal((await last()).action,'quit');
  await page.setViewportSize({width:680,height:470});
  for(const dir of ['left','right']){
    poster.theme.content_position=dir;
    await init('wizard',{project:poster,detection:fresh});
    for(let i=0;i<4;i++){
      await assertGrip();
      await assertProgress(i+1,poster.steps.length);
      const rect=await page.locator('.wizard-main').boundingBox();
      const bg=await page.locator('.backdrop').boundingBox();
      assert(dir==='left'?rect.x+rect.width<=bg.x+.1:bg.x+bg.width<=rect.x+.1);
      assert(await btn('next').evaluate(b=>b.getBoundingClientRect().right<=window.innerWidth && b.getBoundingClientRect().bottom<=window.innerHeight));
      if(i===3) break;
      await click('next');
    }
    await screenshot('poster-review-'+dir);
  }
  await page.setViewportSize({width:820,height:540});
  for(const layout of ['top','minimal','sidebar']){
    const sample=structuredClone(project);
    sample.theme.layout=layout;
    await page.setViewportSize({width:680,height:470});
    await init('wizard',{project:sample,detection:fresh});
    await assertArt('ferris');
    assert(await page.evaluate(()=>{
      const rect=sel=>document.querySelector(sel).getBoundingClientRect();
      const guide=rect('.ferris'), title=rect('.wizard h1'), next=rect('[data-action=next]');
      const area=rect('.wizard section');
      return guide.width>100 && guide.height>120 && (guide.right<=title.left || guide.left>=title.right)
        && (document.querySelector('.wizard.sidebar') || (guide.top>=area.top && guide.bottom<=area.bottom))
        && next.bottom<=window.innerHeight && next.right<=window.innerWidth;
    }),layout);
    await screenshot('welcome-'+layout+'-small');
  }
  await page.setViewportSize({width:820,height:540});
  await init('wizard',{certificate:'ab'.repeat(32),trusted:false,detection:fresh});
  await assertArt('ferris');
  await assertProgress(1,project.steps.length);
  await screenshot('welcome');
  await click('next');
  await assertProgress(2,project.steps.length);
  await click('previous');
  await assertProgress(1,project.steps.length);
  await click('next');
  await assertArt('package');
  await screenshot('components');
  await click('next');
  await click('browse');
  await receive({type:'result',action:'browse',ok:true,data:'C:\\Sample App'});
  assert.deepEqual(await last(),{action:'detect',directory:'C:\\Sample App'});
  assert.equal(await btn('next').isDisabled(),true);
  await detected('C:\\Sample App');
  await click('next');
  await assertProgress(4,project.steps.length);
  await screenshot('review');
  await click('next');
  await assertProgress(5,project.steps.length);
  assert.deepEqual(await last(),{action:'install',directory:'C:\\Sample App',modules:['core'],acceptLicense:false,allowBuild:false,
    mode:'install',accept_rollback:false});
  await receive({type:'progress',percent:42,message:'작업 중'});
  await assertProgress(5,project.steps.length,42);
  // Measure the painted fills after the transition, as well as the targets.
  const painted=async percent=>{
    const divider=page.locator('#wizard .wizard-divider');
    await divider.evaluate(el=>Promise.all(el.getAnimations({subtree:true}).map(a=>a.finished)));
    const [phase,install]=await divider.locator('i').evaluateAll(layers=>layers.map(bar=>({
      width:100*bar.getBoundingClientRect().width/bar.parentElement.getBoundingClientRect().width,
      color:getComputedStyle(bar).backgroundColor
    })));
    assert.ok(Math.abs(phase.width-500/project.steps.length)<0.1);
    assert.ok(Math.abs(install.width-percent)<0.1);
    assert.notEqual(phase.color,install.color);
    assert.equal(await page.locator('#wizard [role=progressbar]').count(),2);
  };
  await painted(42);
  await screenshot('progress');
  await receive({type:'progress',percent:92,message:'마무리 중'});
  await painted(92);
  await receive({type:'result',action:'install',ok:false,message:'설치 실패'});
  await assertProgress(5,project.steps.length,92);
  await click('retry');
  await assertProgress(5,project.steps.length,0);
  await receive({type:'result',action:'install',ok:true,message:'완료'});
  await assertProgress(project.steps.length,project.steps.length,100);
  await click('next');
  assert.deepEqual(await last(),{action:'quit'});

  // Even with no review page a transitive dependency cannot start a build without approval.
  const custom=structuredClone(project);
  custom.modules[0].depends=['compiler'];
  custom.modules.push({...draft.project.modules[1],id:'compiler',selected:false});
  custom.steps=custom.steps.filter(step=>['components','install','finish'].includes(step.kind));
  await page.setViewportSize({width:680,height:470});
  await init('wizard',{project:custom,certificate:'cd'.repeat(32),trusted:false});
  assert.equal(await btn('module:1').isDisabled(),true);
  await click('next');
  const accept=page.locator('#prompt button[value=ok]');
  assert.equal(await accept.isDisabled(),true);
  await click('agree-build');
  await page.locator('#prompt button[value=cancel]').click();
  await click('next');
  assert.equal((await last()).action,'quit');
  assert.equal(await accept.isDisabled(),true);
  await click('agree-build');
  await accept.click();
  await page.waitForSelector('#progress');
  assert.deepEqual((await last()).modules,['core','compiler']);
  assert.equal((await last()).allowBuild,true);
  await receive({type:'close'});
  await accept.click();
  await page.waitForFunction(()=>window.messages.at(-1).action==='cancel');

  // Use mouse drag events to catch accidental collisions with other drag handlers.
  await page.setViewportSize({width:1376,height:860});
  await init('studio');
  await btn('choose:0').dragTo(btn('choose:1'));
  assert.match(await btn('build').textContent(),/EXE \+ MSI/);
  await click('build');
  assert.equal((await last()).both,true);
  assert.equal('both' in (await last()).project,false);
  assert.equal((await last()).project.steps[0].kind,'components');
  await receive({type:'result',action:'build',ok:true,message:'완료',data:{
    exe:{output:'dist/app.exe',signature:{certificate_sha256:'1234',trusted:true},sha256:'123a'},
    msi:{output:'dist/app.msi',signature:{certificate_sha256:'5678',trusted:false},sha256:'567b'}
  }});
  const pairedLog=await page.locator('#logs').textContent();
  for(const value of ['dist/app.exe · 신뢰된 서명','dist/app.msi · Windows에서 신뢰하지 않는 서명','1234','5678','123a','567b'])
    assert.ok(pairedLog.includes(value),value);

  // Studio keeps its Korean UI and user-authored copy when changing the wizard language.
  await click('tab:project');
  await bind('wizard_language').selectOption('en');
  await click('save');
  assert.equal((await last()).project.wizard_language,'en');
  await receive({type:'result',action:'save',ok:true,message:'저장 완료'});
  await click('tab:design');
  assert.equal(await btn('save').textContent(),'저장');
  await click('preview');
  assert.equal(await btn('next').textContent(),'Next');
  assert.equal(await page.locator('.wizard h1').textContent(),project.steps[1].title);
  await page.getByRole('button',{name:'Exit preview'}).click();

  // A single-output build is a Studio preference. It must not change the manifest or undo history.
  const both=page.locator('#build-both');
  await click('tab:project');
  assert.equal(await both.isChecked(),true);
  await both.uncheck();
  assert.equal(await page.locator('#dirty').textContent(),'');
  assert.equal(await btn('build').textContent(),'EXE 빌드');
  assert.equal(await bind('msi_ignore_script').count(),0);
  await page.keyboard.press('Control+b');
  assert.equal((await last()).both,false);
  assert.equal((await last()).project.package_format,'exe');
  await receive({type:'result',action:'build',ok:true,message:'완료',data:{signature:{certificate_sha256:'abcd'}}});
  assert.match(await page.locator('#logs').textContent(),/abcd/);
  await closeLog();
  await bind('package_format').selectOption('msi');
  assert.equal(await btn('build').textContent(),'MSI 빌드');
  assert.equal(await bind('msi_ignore_script').isChecked(),false);
  assert.equal(await bind('msi_ignore_script').getAttribute('aria-label'),'MSI에서 JavaScript 훅 제외');
  await click('build');
  assert.equal((await last()).both,false);
  assert.equal((await last()).project.package_format,'msi');
  await receive({type:'result',action:'build',ok:true});
  await closeLog();
  await both.check();
  assert.match(await bind('msi_ignore_script').getAttribute('aria-label'),/EXE와 MSI 모두/);
  await bind('msi_ignore_script').check();
  await click('tab:script');
  assert.match(await page.locator('.editor .heading small').textContent(),/EXE \+ MSI 빌드에서 제외/);
  assert.equal(await code.inputValue(),script.replace(/\r\n?/g,'\n'));

  // Migration is opt-in and the PC lookup never runs during a preview.
  const oldRule={key:'MyApp_is1',display_name:'My App',publisher:'My Studio',version:'2025 R2',
    strategy:'cleanup',executable:'bin/MyApp.exe',sha256:'ab'.repeat(32),files:['bin/MyApp.exe'],args:[]};
  await init('studio');
  await click('tab:project');
  await click('section:migrations');
  await click('insert:migrations');
  await bind('migrations.0.key').fill(oldRule.key);
  await bind('migrations.0.executable').fill(oldRule.executable);
  await bind('migrations.0.files').fill('bin/MyApp.exe\nobsolete.dll');
  await click('inspect-legacy:0');
  assert.deepEqual(await last(),{action:'inspect-legacy',key:oldRule.key,strategy:'cleanup',executable:oldRule.executable});
  await receive({type:'result',action:'inspect-legacy',ok:true,data:{rule:oldRule,directory:'C:\\Programs\\My App'}});
  assert.equal(await bind('migrations.0.sha256').inputValue(),oldRule.sha256);
  assert.equal(await bind('migrations.0.files').inputValue(),'bin/MyApp.exe\nobsolete.dll');
  if(await page.locator('.log-panel').isVisible()) await closeLog();
  await click('section:migrations');
  await screenshot('migration-settings');
  await click('save');
  const savedRule=(await last()).project.migrations[0];
  assert.equal(savedRule.directory,undefined);
  await receive({type:'result',action:'save',ok:true});
  await click('preview-migration:0');
  assert.match(await page.locator('.detected').innerText(),/C:\\Programs/);
  assert.equal(await btn('next').isDisabled(),true);
  assert.match(await page.locator('.migration-method').innerText(),/obsolete.dll/);
  await page.keyboard.press('Escape');
  await click('tab:project');
  await bind('migrations.0.strategy').selectOption('uninstall');
  assert.equal(await bind('migrations.0.executable').inputValue(),'');
  assert.equal(await bind('migrations.0.sha256').inputValue(),'');
  await bind('migrations.0.args').fill('/SILENT\n/NORESTART');
  await bind('migrations.0.strategy').selectOption('msi');
  assert.equal(await bind('migrations.0.args').count(),0);
  await click('delete:migrations:0');
  assert.equal(await bind('migrations.0.key').count(),0);

  // Old projects have no packaging keys. Scope is independent of the output format.
  const legacy=structuredClone(project);
  legacy.theme=structuredClone(catalog[1].theme);
  delete legacy.theme.welcome_art;
  for(const key of ['package_format','scope','msi_ignore_script','services','drivers','settings','autoupdate']) delete legacy[key];
  await init('studio',{project:legacy,studio_theme:'mint'});
  assert.equal(await page.locator('html').getAttribute('data-studio-theme'),'mint');
  await assertArt('package');
  await click('tab:project');
  assert.equal(await bind('package_format').inputValue(),'exe');
  assert.equal(await bind('settings.files').inputValue(),'');
  assert.equal(await bind('autoupdate.timeout_secs').inputValue(),'15');
  assert.equal(await bind('autoupdate.force_close').isChecked(),false);
  assert.equal(await bind('scope').isDisabled(),false);
  assert.equal(await bind('msi_ignore_script').isChecked(),false);
  assert.equal(await btn('insert:services').isDisabled(),true);
  await bind('package_format').selectOption('msi');
  assert.equal(await bind('scope').inputValue(),'user');
  assert.equal(await btn('insert:drivers').isDisabled(),true);
  assert.match(await page.locator('#system').textContent(),/HKCU/);
  await bind('scope').selectOption('machine');
  assert.equal(await bind('autoupdate.executable').count(),0);
  assert.match(await page.locator('#autoupdate').textContent(),/현재 사용자/);
  await bind('msi_ignore_script').check();
  assert.match(await page.locator('#system').textContent(),/HKLM/);
  assert.match(await bind('app.install_dir').getAttribute('aria-label'),/%ProgramFiles%/);
  await screenshot('msi');
  await click('section:services');
  await click('insert:services');
  assert.equal(await bind('services.0.account').inputValue(),'local_service');
  await bind('services.0.name').fill('StudioWorker');
  await bind('services.0.display_name').fill('Studio Worker');
  await bind('services.0.description').fill('작업 큐를 처리합니다.');
  await bind('services.0.path').fill('bin/worker.exe');
  await bind('services.0.account').selectOption('network_service');
  await bind('services.0.start_on_install').check();
  await bind('services.0.start').selectOption('disabled');
  assert.equal(await bind('services.0.start_on_install').isDisabled(),true);
  assert.equal(await bind('services.0.start_on_install').isChecked(),false);
  await bind('services.0.start').selectOption('auto');
  await bind('services.0.start_on_install').check();
  await click('section:services');
  await screenshot('msi-service');
  await page.setViewportSize({width:1024,height:650});
  await click('section:drivers');
  await click('insert:drivers');
  await bind('drivers.0.id').fill('device');
  await click('pick-driver:drivers.0.inf');
  assert.deepEqual(await last(),{action:'pick',folder:false});
  await receive({type:'result',action:'pick',ok:true,data:'drivers/device.inf'});
  await bind('drivers.0.catalog').fill('drivers/device.cat');
  await bind('drivers.0.sha256').fill('ab'.repeat(32));
  assert.equal(await bind('drivers.0.install').isChecked(),false);
  await bind('drivers.0.install').check();
  await click('section:drivers');
  assert.ok(await page.locator('.project-sheet').evaluate(el=>el.scrollWidth<=el.clientWidth));
  await screenshot('msi-driver');
  assert.ok(await page.locator('.topbar').evaluate(el=>el.scrollWidth<=el.clientWidth));
  await click('summary');
  assert.match(await page.locator('#prompt').innerText(),/StudioWorker/);
  await accept.click();
  await page.locator('#prompt').waitFor({state:'detached'});
  await page.keyboard.press('F5');
  assert.equal(await page.locator('#wizard').count(),1);
  await click('next');
  await click('next');
  assert.equal(await page.locator('#location').isEditable(),false);
  assert.equal(await page.locator('#location').inputValue(),'%ProgramFiles%\\My App');
  assert.equal(await btn('browse').count(),0);
  await page.keyboard.press('Escape');
  await click('build');
  const msi=await last();
  assert.equal(msi.action,'build');
  assert.equal(msi.both,true);
  assert.equal(msi.project.package_format,'msi');
  assert.equal(msi.project.scope,'machine');
  assert.equal(msi.project.msi_ignore_script,true);
  assert.deepEqual(msi.project.autoupdate,{executable:'',args:[],notice:'',timeout_secs:15,force_close:false});
  assert.equal(msi.script,script);
  assert.deepEqual(msi.project.steps,project.steps);
  assert.deepEqual(msi.project.services,[{
    name:'StudioWorker',display_name:'Studio Worker',description:'작업 큐를 처리합니다.',
    path:'bin/worker.exe',account:'network_service',start:'auto',start_on_install:true
  }]);
  assert.deepEqual(msi.project.drivers,[{
    id:'device',inf:'drivers/device.inf',catalog:'drivers/device.cat',sha256:'ab'.repeat(32),install:true
  }]);
  await receive({type:'result',action:'build',ok:true,message:'빌드 완료'});
  await init('studio',{project:msi.project});
  await click('tab:project');
  assert.equal(await bind('services.0.path').inputValue(),'bin/worker.exe');
  await bind('package_format').selectOption('exe');
  assert.equal(await bind('scope').inputValue(),'machine');
  assert.equal(await btn('insert:services').isDisabled(),false);
  assert.equal(await btn('insert:drivers').isDisabled(),false);
  assert.equal(await bind('drivers.0.id').inputValue(),'device');
  await click('validate');
  assert.deepEqual((await last()).project,{...msi.project,package_format:'exe'});
  await receive({type:'result',action:'validate',ok:true});
  await closeLog();
  await bind('scope').selectOption('user');
  await accept.click();
  assert.equal(await bind('scope').inputValue(),'machine');
  await click('delete:services:0');
  await click('delete:drivers:0');
  await click('undo');
  assert.equal(await bind('drivers.0.inf').inputValue(),'drivers/device.inf');
  await click('redo');
  await bind('scope').selectOption('user');
  assert.equal(await bind('scope').inputValue(),'user');
  await page.setViewportSize({width:1376,height:860});

  // Only per-user installs can stop and relaunch the app. Both formats use the same options.
  const auto=structuredClone(legacy);
  auto.app.id='dev.example.notes';
  auto.app.name=auto.app.install_dir='Notes';
  auto.shortcuts=[
    {name:'Notes Tools',path:'bin/tools.exe',location:'desktop'},
    {name:'Notes',path:'bin/Notes.EXE',location:'start_menu'}
  ];
  await init('studio',{project:auto,root:'C:\\Projects\\Notes'});
  await click('tab:project');
  await click('section:autoupdate');
  const autoField=key=>bind('autoupdate.'+key);
  const timeout=autoField('timeout_secs');
  assert.match(await autoField('executable').getAttribute('placeholder'),/bin\/Notes\.EXE/);
  await bind('shortcuts.1.path').fill('guide.txt');
  assert.match(await autoField('executable').getAttribute('placeholder'),/bin\/tools\.exe/);
  await bind('shortcuts.1.path').fill('bin/Notes.EXE');
  const settings={
    executable:'bin/Notes.EXE',args:['--workspace','Project Files, 2026','--restore'],
    notice:'업데이트 후 편집기가 다시 시작됩니다.\n작업을 저장한 뒤 계속하세요.',
    timeout_secs:30,force_close:true
  };
  await autoField('executable').fill(settings.executable);
  await autoField('args').fill(settings.args.join('\n')+'\n');
  await autoField('notice').fill(settings.notice);
  const countMessages=()=>page.evaluate(()=>messages.length);
  const beforeInvalid=await countMessages();
  for(const value of ['','0','121','2.5']) {
    await timeout.fill(value);
    assert.equal(await timeout.evaluate(input=>input.checkValidity()),false);
    await click('save');
    assert.equal(await countMessages(),beforeInvalid);
  }
  await bind('package_format').selectOption('msi');
  assert.equal(await bind('package_format').inputValue(),'exe');
  for(const value of ['1','120','30']) {
    await timeout.fill(value);
    assert.equal(await timeout.evaluate(input=>input.checkValidity()),true);
  }
  await autoField('force_close').check();
  await page.setViewportSize({width:1280,height:650});
  await click('section:autoupdate');
  assert.match(await page.locator('#autoupdate .warning').innerText(),/저장하지 않은 작업/);
  await screenshot('autoupdate');
  await click('save');
  const savedAuto=(await last()).project;
  assert.deepEqual(savedAuto.autoupdate,settings);
  checkAutoUpdateCLI(savedAuto,savedRule);
  await receive({type:'result',action:'save',ok:true});
  await init('studio',{project:savedAuto,root:'C:\\Projects\\Notes'});
  await click('tab:project');
  await bind('package_format').selectOption('msi');
  assert.equal(await page.locator('#package-issues .warning').count(),0);
  assert.deepEqual(await page.locator('#autoupdate code').allTextContents(),['setup.exe --autoupdate','rsi install setup.msi --autoupdate']);
  for(const key of Object.keys(settings)) assert.equal(await autoField(key).isDisabled(),false);
  await page.setViewportSize({width:1024,height:650});
  await click('section:autoupdate');
  assert.ok(await page.locator('.project-sheet').evaluate(el=>el.scrollWidth<=el.clientWidth));
  await screenshot('autoupdate-msi');
  await click('validate');
  assert.deepEqual((await last()).project.autoupdate,settings);
  await receive({type:'result',action:'validate',ok:true});
  await bind('scope').selectOption('machine');
  assert.equal(await autoField('notice').count(),0);
  assert.match(await page.locator('#package-issues').innerText(),/자동 업데이트/);
  await closeLog();
  await click('reset-autoupdate');
  assert.equal(await btn('reset-autoupdate').count(),0);
  await click('undo');
  assert.equal(await btn('reset-autoupdate').count(),1);
  await bind('scope').selectOption('user');
  await bind('package_format').selectOption('exe');
  assert.equal(await autoField('notice').inputValue(),settings.notice);
  assert.equal(await autoField('args').inputValue(),settings.args.join('\n'));
  await autoField('force_close').uncheck();
  await click('undo');
  assert.equal(await autoField('force_close').isChecked(),true);
  await click('tab:json');
  assert.deepEqual(JSON.parse(await code.inputValue()).autoupdate,settings);
  await click('build');
  assert.deepEqual((await last()).project.autoupdate,settings);
  await receive({type:'result',action:'build',ok:true});
  await page.setViewportSize({width:1376,height:860});

  // MSI shares per-user module sources, steps, scripts, requirements, and interactive preview.
  const shared=structuredClone(draft.project);
  shared.requirements.tools=['cargo'];
  await init('studio',{project:shared,script:draft.script});
  await click('tab:project');
  await bind('package_format').selectOption('msi');
  assert.match(await page.locator('#package-issues').innerText(),/제품 ID/);
  await bind('app.id').fill('dev.example.studio');
  assert.equal(await page.locator('#package-issues .warning').count(),0);
  await bind('scope').selectOption('machine');
  assert.match(await page.locator('#package-issues').textContent(),/소스 빌드/);
  await bind('scope').selectOption('user');
  await click('tab:modules');
  assert.equal(await bind('modules.0.kind').isDisabled(),false);
  await click('choose:1');
  assert.equal(await bind('modules.1.kind').inputValue(),'build');
  await click('add-module');
  await bind('modules.2.kind').selectOption('download');
  await bind('modules.2.url').fill('https://example.invalid/extra.zip');
  await click('tab:script');
  assert.equal(await code.inputValue(),draft.script);
  assert.equal(await page.locator('.editor .heading small').innerText(),'JavaScript');
  await click('tab:design');
  await click('preview');
  await click('next');
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-license');
  await click('next');
  await click('next');
  await page.locator('#location').fill('D:\\Custom');
  await click('next');
  assert.match(await page.locator('.review').innerText(),/D:\\Custom/);
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-build');
  assert.equal(await btn('next').isDisabled(),false);
  await page.keyboard.press('Escape');
  await click('save');
  assert.deepEqual((await last()).project.steps,shared.steps);
  assert.deepEqual((await last()).project.modules.slice(0,2),shared.modules);
  assert.equal((await last()).project.modules[2].kind,'download');
  assert.deepEqual((await last()).project.requirements,shared.requirements);
  assert.equal((await last()).script,draft.script);
  assert.equal('both' in await last(),false);
  const remoteProject=(await last()).project;
  await receive({type:'result',action:'save',ok:true});

  // Only an explicit file selection changes a module's HTTPS policy.
  const server={mode:'server',certificates:[
    {der:'U2VydmVyMQ==',sha256:'ab'.repeat(32)},{der:'U2VydmVyMg==',sha256:'cd'.repeat(32)}]};
  const ca={mode:'ca',certificates:[{der:'Um9vdENB',sha256:'ef'.repeat(32)}]};
  const importTls=async mode=>{
    await click('import-tls:'+mode);
    assert.deepEqual(await last(),{action:'import-tls',mode});
  };
  const replyTls=data=>receive({type:'result',action:'import-tls',ok:true,data});
  const fingerprints=page.locator('.tls-fingerprints code');
  const tlsMode=page.locator('.tls-mode');
  const checkHttps=async index=>{
    const url=bind(`modules.${index}.url`), warning=page.locator('#tls-policy .warning');
    await url.fill('http://127.0.0.1/source.zip');
    assert.match(await warning.innerText(),/https:\/\//);
    await url.fill('');
    assert.equal(await warning.count(),0);
    await url.fill(remoteProject.modules[index].url);
    assert.equal(await warning.count(),0);
  };
  assert(!remoteProject.modules.some(m=>'tls' in m));
  assert(!await page.evaluate(()=>messages.some(m=>m.action==='import-tls')));
  remoteProject.modules[1].sha256='12'.repeat(32);
  remoteProject.modules[2].sha256='34'.repeat(32);
  await page.setViewportSize({width:1024,height:650});
  await init('studio',{project:remoteProject});
  await click('tab:modules');
  assert.equal(await tlsMode.count(),0);
  await click('choose:1');
  assert.match(await tlsMode.innerText(),/시스템 인증서/);
  await importTls('server');
  await click('choose:2');
  await replyTls(server);
  assert.equal(await fingerprints.count(),0);
  await checkHttps(2);
  await click('choose:1');
  assert.equal(await fingerprints.count(),0);
  await importTls('server');
  await replyTls(server);
  assert.deepEqual(await fingerprints.allTextContents(),server.certificates.map(c=>c.sha256));
  assert.ok(await page.locator('.sheet').evaluate(el=>el.scrollWidth<=el.clientWidth));
  assert.doesNotMatch(await page.locator('.tls-settings').innerHTML(),/U2VydmVy/);
  await screenshot('tls-server');
  await checkHttps(1);
  await importTls('ca');
  await replyTls(null);
  await importTls('ca');
  await receive({type:'result',action:'import-tls',ok:false,message:'잘못된 인증서'});
  assert.match(await page.locator('#prompt').innerText(),/잘못된 인증서/);
  await accept.click();
  assert.equal(await fingerprints.count(),2);
  await importTls('ca');
  await replyTls(ca);
  assert.match(await tlsMode.innerText(),/내장 CA/);
  await click('undo');
  assert.equal(await fingerprints.count(),2);
  await click('choose:2');
  await importTls('ca');
  await replyTls(ca);
  await bind('modules.2.kind').selectOption('build');
  assert.equal(await fingerprints.innerText(),ca.certificates[0].sha256);
  await bind('modules.2.kind').selectOption('download');
  await click('save');
  const pinned=(await last()).project;
  assert.deepEqual(pinned.modules.map(m=>m.tls),[undefined,server,ca]);
  await receive({type:'result',action:'save',ok:true});
  await init('studio',{project:pinned});
  await click('tab:modules');
  await click('choose:2');
  assert.equal(await fingerprints.innerText(),ca.certificates[0].sha256);
  await click('reset-tls');
  assert.match(await tlsMode.innerText(),/시스템 인증서/);
  await click('choose:1');
  await bind('modules.1.kind').selectOption('local');
  assert.equal(await tlsMode.count(),0);
  await click('save');
  assert(!(await last()).project.modules.some(m=>'tls' in m));
  await receive({type:'result',action:'save',ok:true});

  await page.setViewportSize({width:680,height:470});
  for(const language of ['ko','en']) {
    const steps=language==='ko'?project.steps:JSON.parse(fs.readFileSync('templates/steps.en.json','utf8'));
    const reviewProject={...pinned,steps:steps.slice(3),wizard_language:language,
      modules:pinned.modules.map((m,i)=>({...m,name:['Core','Tools','Extras'][i]})),theme:{...project.theme,resizable:false}};
    await init('wizard',{project:reviewProject,detection:fresh});
    for(const summary of await page.locator('.wizard summary').all()) await summary.click();
    assert.match(await page.locator('.permission .tls-review').innerText(),language==='ko'?/서버 인증서 고정/:/Pinned server/);
    assert.match(await page.locator('.tls-review').first().innerText(),language==='ko'?/내장 CA/:/Embedded CAs/);
    assert.deepEqual(await fingerprints.allTextContents(),[...ca.certificates,...server.certificates].map(c=>c.sha256));
    assert.match(await page.locator('.permission .build-details').innerText(),/12121212/);
    assert.ok(await page.locator('.wizard section').evaluate(el=>el.scrollWidth<=el.clientWidth));
    assert.doesNotMatch(await page.locator('.wizard').innerHTML(),/U2VydmVy|Um9vdENB/);
    await screenshot('tls-review-'+language);
    assert(await btn('next').isDisabled());
    await click('agree-build');
    assert(await btn('next').isEnabled());
  }
  await page.setViewportSize({width:1376,height:860});
  await init('studio',{project:{...project,package_format:'msi'}});
  await click('enable-eula');
  assert.equal(await bind('steps.1.body').inputValue(),eula_templates.ko);

  const english=structuredClone(project);
  english.wizard_language='en';
  english.app.description='Choose the components and installation folder.';
  english.modules[0].name='Application';
  english.modules[0].description='Required files';
  english.modules.push({...draft.project.modules[1],name:'Tools'});
  english.steps=JSON.parse(fs.readFileSync('templates/steps.en.json','utf8'));
  english.steps.splice(1,0,{kind:'license',title:'Terms',body:'English test terms.',next:'I agree'});
  await page.setViewportSize({width:820,height:540});
  await init('wizard',{project:english,certificate:'ab'.repeat(32),trusted:true});
  const isEnglish=async()=>assert.doesNotMatch(await page.locator('body').innerText(),/[가-힣]/);
  assert.equal(await page.locator('html').getAttribute('lang'),'en');
  await isEnglish();
  await screenshot('welcome-en');
  await click('next');
  await isEnglish();
  assert.equal(await btn('next').textContent(),'I agree');
  await click('agree-license');
  await click('next');
  await isEnglish();
  assert.match(await page.locator('.module-options').innerText(),/Build from source/);
  await click('next');
  await isEnglish();
  assert.equal(await btn('browse').textContent(),'Browse');
  await click('next');
  await isEnglish();
  await screenshot('review-en');
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-build');
  await click('next');
  await isEnglish();
  await receive({type:'close'});
  await isEnglish();
  assert.equal(await accept.textContent(),'Stop installation');
  await page.locator('#prompt button[value=cancel]').click();
  await receive({type:'result',action:'install',ok:false,message:''});
  await isEnglish();
  assert.equal(await btn('retry').textContent(),'Retry');
  await click('retry');
  await receive({type:'result',action:'install',ok:true});
  await isEnglish();
  await click('next');
  assert.equal((await last()).action,'quit');

  // Same-version repair is locked to installed components. Reinstall can change them.
  const maintenance=structuredClone(project);
  maintenance.modules.push({...project.modules[0],id:'extra',name:'설명서',selected:false,required:false});
  const same={installed_version:'1.0.0',action:'repair',choices:['repair','reinstall'],modules:['core','extra'],warning:null};
  const older={installed_version:'0.9.0',action:'update',choices:['update'],modules:['core','extra'],warning:null};
  const newer={installed_version:'2.0.0',action:'rollback',choices:['rollback'],modules:['core','extra'],warning:'Back up first.'};
  const mode=value=>page.locator(`input[name="mode"][value="${value}"]`);
  const advance=async count=>{while(count--) await click('next')};
  const location=page.locator('#location');
  const initialPath='C:\\Programs\\My App';
  const lockDirectory=(directory,detection)=>receive({type:'result',action:'lock-directory',ok:true,data:{...detection,directory}});
  const assertLockedFolder=async (path=initialPath,en=false)=>{
    const before=await countMessages();
    assert.equal(await btn('browse').count(),0);
    assert.equal(await location.isEditable(),false);
    assert.equal(await location.inputValue(),path);
    assert.equal(await location.getAttribute('aria-describedby'),'detection');
    assert.equal(await page.locator('.wizard h1').textContent(),en?'Installation folder':'설치 위치');
    assert.match(await page.locator('#detection').textContent(),en?/existing installation folder cannot be changed/:/기존 설치 폴더는 변경/);
    assert.equal(await page.locator('.wizard section p').count(),0);
    // Neither delayed responses nor stray input events may replace the fixed path.
    await receive({type:'result',action:'browse',ok:true,data:'D:\\Other'});
    await detected('D:\\Other');
    await lockDirectory('D:\\Other',newer);
    await location.evaluate(el=>{
      el.value='D:\\Override';
      el.dispatchEvent(new Event('input',{bubbles:true}));
    });
    assert.equal(await location.inputValue(),path);
    assert.equal(await countMessages(),before);
    assert(await btn('next').isEnabled());
  };
  // The installer uses a fixed destination in both machine-scope formats, even in maintenance.
  for(const package_format of ['exe','msi']) {
    const machine={...maintenance,package_format,scope:'machine'};
    const directory='C:\\Program Files\\My App';
    await init('wizard',{project:machine,detection:older,directory});
    assert.equal(await btn('browse').count(),0);
    await advance(3);
    assert.match(await page.locator('#detection').textContent(),/모든 사용자/);
    assert.equal(await page.locator('.wizard h1').textContent(),'설치 위치');
    assert.equal(await page.locator('#location').isEditable(),false);
    assert.equal(await btn('browse').count(),0);
    await receive({type:'result',action:'browse',ok:true,data:'D:\\Other'});
    assert.equal(await page.locator('#location').inputValue(),directory);
    if(package_format==='msi') await screenshot('machine-folder');
    await advance(2);
    assert.equal((await last()).directory,directory);
  }
  const customFolder=structuredClone(msi.project);
  Object.assign(customFolder.steps[2],{title:'공용 폴더',body:'모든 계정이 이 폴더를 공유합니다.'});
  await init('wizard',{project:customFolder,detection:fresh});
  await advance(2);
  assert.equal(await page.locator('.wizard h1').textContent(),customFolder.steps[2].title);
  assert.equal(await page.locator('.wizard section p').textContent(),customFolder.steps[2].body);
  await init('wizard',{project:maintenance,detection:same,requested_modules:['core']});
  assert.equal(await mode('repair').isChecked(),true);
  assert.equal(await btn('browse').count(),0);
  await screenshot('repair');
  await advance(2);
  assert.equal(await btn('module:1').isChecked(),true);
  assert.equal(await btn('module:1').isDisabled(),true);
  await click('next');
  await assertLockedFolder();
  await click('next');
  assert.equal(await btn('next').textContent(),'복구');
  await click('next');
  assert.equal((await last()).mode,'repair');
  assert.equal((await last()).directory,initialPath);
  assert.deepEqual((await last()).modules,['core','extra']);
  await init('wizard',{project:{...maintenance,package_format:'msi'},detection:same});
  await mode('reinstall').check();
  assert.equal(await btn('browse').count(),0);
  await advance(2);
  assert.equal(await btn('module:1').isChecked(),true);
  await click('module:1');
  await click('next');
  await assertLockedFolder();
  await advance(2);
  assert.deepEqual((await last()).modules,['core']);
  assert.equal((await last()).mode,'reinstall');
  assert.equal((await last()).directory,initialPath);
  await receive({type:'result',action:'install',ok:false,message:'설치 실패'});
  await receive({type:'result',action:'browse',ok:true,data:'D:\\Wrong'});
  await click('retry');
  assert.equal((await last()).directory,initialPath);
  assert.equal((await last()).mode,'reinstall');
  await init('wizard',{project:maintenance,detection:same,requested_mode:'reinstall',requested_modules:['core']});
  assert.equal(await mode('reinstall').isChecked(),true);
  await advance(2);
  assert.equal(await btn('module:1').isChecked(),false);

  // Missing-only repair skips license terms, and skips build permission only
  // when detection explicitly rules out the need to run a source build.
  const repairSources={...same,modules:english.modules.map(m=>m.id),repair_build_required:false};
  await init('wizard',{project:english,detection:repairSources});
  await advance(2);
  assert.equal(await btn('module:1').isDisabled(),true);
  await click('previous');
  assert.equal(await page.locator('.publisher').count(),1);
  await advance(2);
  await assertLockedFolder(initialPath,true);
  await click('next');
  assert.equal(await btn('agree-build').count(),0);
  assert.equal(await btn('next').textContent(),'Repair');
  await screenshot('repair-review');
  await click('next');
  assert.equal((await last()).mode,'repair');
  assert.equal((await last()).acceptLicense,false);
  assert.equal((await last()).allowBuild,false);
  await receive({type:'result',action:'install',ok:false,message:'Repair failed.'});
  await click('previous');
  assert.equal(await btn('next').textContent(),'Repair');
  for(let i=0;i<4;i++) await click('previous');
  await mode('reinstall').check();
  assert.equal(await btn('browse').count(),0);
  await advance(2);
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-license');
  await advance(2);
  await assertLockedFolder(initialPath,true);
  await click('next');
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-build');
  await click('next');
  assert.equal((await last()).mode,'reinstall');
  assert.equal((await last()).acceptLicense,true);
  assert.equal((await last()).allowBuild,true);

  // A fresh install can discover an existing app in a custom directory. Only
  // explicitly accepting the path locks it and starts the maintenance flow.
  await init('wizard',{project:english,detection:fresh});
  await click('next');
  await click('agree-license');
  await advance(2);
  await click('browse');
  await receive({type:'result',action:'browse',ok:true,data:'D:\\Missing'});
  await detected('D:\\Missing',repairSources);
  assert(await location.isEditable());
  await click('next');
  assert.deepEqual(await last(),{action:'lock-directory',directory:'D:\\Missing'});
  assert(await btn('next').isDisabled());
  assert(await btn('previous').isDisabled());
  assert(await btn('browse').isDisabled());
  assert.equal(await location.isEditable(),false);
  await receive({type:'result',action:'browse',ok:true,data:'D:\\Other'});
  await detected('D:\\Other',fresh);
  assert.equal(await location.inputValue(),'D:\\Missing');
  await lockDirectory('D:\\Missing',{...repairSources,repair_build_required:true});
  assert.equal(await btn('browse').count(),0);
  assert.match(await page.locator('.detected').innerText(),/D:\\Missing/);
  await advance(3);
  await assertLockedFolder('D:\\Missing',true);
  await screenshot('locked-folder-en');
  await click('next');
  assert.equal(await btn('next').textContent(),'Repair');
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-build');
  await click('next');
  assert.equal((await last()).mode,'repair');
  assert.equal((await last()).acceptLicense,false);
  assert.equal((await last()).allowBuild,true);
  assert.equal((await last()).directory,'D:\\Missing');

  // Even a license-only project must still gate any build through the dialog.
  const licenseOnly=structuredClone(english);
  licenseOnly.steps=licenseOnly.steps.filter(s=>['license','install','finish'].includes(s.kind));
  await init('wizard',{project:licenseOnly,detection:{...same,modules:repairSources.modules}});
  assert.equal(await btn('next').textContent(),'Repair');
  await mode('reinstall').check();
  assert.equal(await btn('next').textContent(),'Next');
  await mode('repair').check();
  await click('next');
  assert.equal(await accept.isDisabled(),true);
  await click('agree-build');
  await accept.click();
  await page.waitForSelector('#progress');
  assert.equal((await last()).acceptLicense,false);
  assert.equal((await last()).allowBuild,true);
  await init('wizard',{project:licenseOnly,detection:repairSources});
  await click('next');
  assert.equal(await page.locator('#prompt').count(),0);
  assert.equal((await last()).allowBuild,false);
  assert.equal((await last()).acceptLicense,false);

  // A matching prefix while typing must not lock the folder before Next.
  await init('wizard',{project:maintenance,detection:fresh});
  await advance(2);
  await location.fill('D:\\App');
  await page.waitForFunction(()=>messages.at(-1).directory==='D:\\App');
  await detected('D:\\App',same);
  assert(await location.isEditable());
  assert.equal((await last()).action,'detect');
  await location.fill('D:\\App Two');
  await page.waitForFunction(()=>messages.at(-1).directory==='D:\\App Two');
  await detected('D:\\App Two',fresh);
  await advance(2);
  assert.equal((await last()).action,'install');
  assert.equal((await last()).mode,'install');
  assert.equal((await last()).directory,'D:\\App Two');

  // A typed folder must finish detection before advancing. Ignore stale responses.
  await init('wizard',{project:maintenance,detection:fresh});
  await advance(2);
  await location.fill('D:\\A');
  assert.equal(await btn('next').isDisabled(),true);
  await page.waitForFunction(()=>messages.at(-1).directory==='D:\\A');
  await location.fill('D:\\B');
  await detected('D:\\A',newer);
  assert.deepEqual(await last(),{action:'detect',directory:'D:\\B'});
  assert.equal(await btn('next').isDisabled(),true);
  await receive({type:'result',action:'detect',ok:false,message:'서명자를 확인하세요.'});
  assert.match(await page.locator('#detection').innerText(),/서명자/);
  assert.equal(await btn('next').isDisabled(),true);
  await click('detect');
  await detected('D:\\B',older);
  await click('next');
  assert.deepEqual(await last(),{action:'lock-directory',directory:'D:\\B'});
  await receive({type:'result',action:'lock-directory',ok:false,message:'설치가 변경되었습니다.'});
  assert.match(await page.locator('#detection').innerText(),/변경/);
  assert(await location.isEditable());
  assert(await btn('browse').isEnabled());
  assert(await btn('previous').isEnabled());
  assert(await btn('next').isDisabled());
  await click('detect');
  await detected('D:\\B',older);
  await click('next');
  await lockDirectory('D:\\B',older);
  assert.equal(await mode('update').isChecked(),true);
  assert.equal(await btn('browse').count(),0);
  await screenshot('update');
  await advance(2);
  assert.equal(await btn('module:1').isChecked(),true);
  await click('next');
  await assertLockedFolder('D:\\B');
  await click('next');
  assert.match(await page.locator('.review').innerText(),/업데이트/);
  assert.equal(await btn('next').textContent(),'업데이트');
  await click('next');
  assert.equal((await last()).directory,'D:\\B');
  assert.equal((await last()).mode,'update');
  assert.equal((await last()).accept_rollback,false);

  // Rollback consent remains bound to the original location, even on Back and
  // even without a review page. Late messages must not trigger a fresh install.
  const compact=structuredClone(maintenance);
  compact.steps=compact.steps.filter(s=>['directory','install','finish'].includes(s.kind));
  await init('wizard',{project:compact,detection:newer});
  await screenshot('rollback');
  assert.match(await page.locator('.rollback-warning').innerText(),/마이그레이션/);
  assert.equal(await btn('next').isDisabled(),true);
  assert.equal(await btn('browse').count(),0);
  await receive({type:'result',action:'browse',ok:true,data:'D:\\Other'});
  await receive({type:'result',action:'detect',ok:false,message:'기존 설치와 충돌합니다.'});
  assert.equal(await page.locator('#prompt').count(),0);
  assert.equal(await btn('next').isDisabled(),true);
  assert.match(await page.locator('.detected').innerText(),/C:\\Programs/);
  await click('agree-rollback');
  await click('next');
  await assertLockedFolder();
  await click('previous');
  assert.equal(await btn('agree-rollback').isChecked(),true);
  assert.equal(await btn('browse').count(),0);
  await advance(2);
  assert.equal((await last()).mode,'rollback');
  assert.equal((await last()).accept_rollback,true);
  assert.equal((await last()).directory,initialPath);

  const transition=structuredClone(compact);
  transition.settings.files=['prefs.ini'];
  const migrate={...fresh,action:'migrate',choices:['migrate'],installed_version:oldRule.version,
    migration:{rule:{...oldRule,files:['bin/MyApp.exe','obsolete.dll']}}};
  await init('wizard',{project:transition,detection:migrate});
  await screenshot('migration-wizard');
  assert.equal(await btn('next').isDisabled(),true);
  assert.equal(await btn('agree-migration').isChecked(),false);
  assert.match(await page.locator('.migration-method').innerText(),/prefs.ini/);
  await click('agree-migration');
  await click('next');
  await assertLockedFolder();
  await click('next');
  assert.equal((await last()).mode,'migrate');
  assert.equal((await last()).accept_migration,true);
  for(const strategy of ['uninstall','msi']) {
    const rule={...oldRule,strategy,executable:'unins000.exe',files:[],args:['/SILENT','<em>']};
    await init('wizard',{project:transition,detection:{...migrate,installed_version:'',migration:{rule}}});
    assert.equal(await btn('next').isDisabled(),true);
    assert.match(await page.locator('.rollback-warning').innerText(),/되돌릴 수 없/);
    assert.equal(await page.locator('.migration-method em').count(),0);
    if(strategy==='uninstall') await screenshot('migration-uninstall');
  }

  // A custom install path is visible on both pages, including narrow posters.
  const studioDirectory='D:\\Apps\\RS Installer Studio';
  await init('wizard',{project:studioSetup,directory:studioDirectory,
    detection:{...older,installed_version:'0.10.0',modules:['core','guide']}});
  await screenshot('locked-maintenance');
  await advance(3);
  await assertLockedFolder(studioDirectory);
  await screenshot('locked-folder');
  await page.setViewportSize({width:680,height:470});
  await assertLockedFolder(studioDirectory);
  assert.ok(await page.locator('.wizard section').evaluate(el=>el.scrollWidth<=el.clientWidth && el.scrollHeight<=el.clientHeight));
  await screenshot('locked-folder-small');
  await page.setViewportSize({width:820,height:540});

  // A rollback also needs the author's license and explicit source build consent.
  const rollback={...newer,modules:english.modules.map(m=>m.id)};
  await init('wizard',{project:english,detection:rollback,certificate:'ab'.repeat(32),trusted:true});
  await isEnglish();
  await screenshot('rollback-en');
  await page.setViewportSize({width:680,height:470});
  await screenshot('rollback-small');
  assert.ok(await page.locator('.wizard section').evaluate(el=>el.scrollWidth<=el.clientWidth && el.scrollHeight<=el.clientHeight));
  await page.setViewportSize({width:820,height:540});
  assert.match(await page.locator('.rollback-warning').innerText(),/cannot be restored/);
  await click('agree-rollback');
  await advance(2);
  assert.equal(await btn('next').isDisabled(),true);
  await click('agree-license');
  await advance(3);
  assert.equal(await btn('next').isDisabled(),true);
  await isEnglish();
  await screenshot('rollback-review');
  await click('agree-build');
  await click('next');
  assert.equal((await last()).mode,'rollback');
  assert.equal((await last()).acceptLicense,true);
  assert.equal((await last()).allowBuild,true);
  assert.equal((await last()).accept_rollback,true);
  // Add from a later page. The agreement follows Welcome and keeps a single
  // editable copy in the project, independent of the original input file.
  await page.setViewportSize({width:1376,height:860});
  await init('studio');
  await click('choose:4');
  await click('enable-eula');
  const body=bind('steps.1.body');
  assert.equal(await body.inputValue(),eula_templates.ko);
  assert.equal(await btn('choose:1').getAttribute('draggable'),'false');
  assert(await btn('up').isDisabled() && await btn('down').isDisabled());
  assert.equal(await btn('enable-eula').count(),0);
  await page.mouse.move(0,0);
  await screenshot('eula-studio');
  await click('edit-eula');
  const draftText=page.locator('.license-draft');
  const closeDialog=async(ok=true)=>{
    await (ok?accept:page.locator('#prompt button[value=cancel]')).click();
    await page.locator('#prompt').waitFor({state:'detached'});
  };
  assert.equal(await draftText.inputValue(),eula_templates.ko);
  await draftText.fill('수정한 약관입니다.');
  await closeDialog();
  assert.equal(await body.inputValue(),'수정한 약관입니다.');
  await click('import-eula');
  assert.equal((await last()).action,'import-eula');
  const imported='자체 약관 <img src=x> & {publisher}\n파일에서 불러온 본문';
  const replyEula=data=>receive({type:'result',action:'import-eula',ok:true,data});
  await replyEula(null);
  assert.equal(await body.inputValue(),'수정한 약관입니다.');
  await replyEula(imported);
  await closeDialog();
  assert.equal(await body.inputValue(),imported);
  assert.equal(await page.locator('.license-text img').count(),0);
  assert((await page.locator('.license-text').innerText()).includes(project.app.publisher));
  await click('standard-eula');
  await closeDialog(false);
  assert.equal(await body.inputValue(),imported);
  await click('standard-eula');
  await closeDialog();
  assert.equal(await body.inputValue(),eula_templates.ko);
  await click('undo');
  assert.equal(await body.inputValue(),imported);
  await click('redo');
  await click('choose:0');
  await click('menu');
  assert.equal(await btn('add-step:license').count(),0);
  await click('add-step:custom');
  await click('save');
  const withTerms=(await last()).project;
  assert.deepEqual(withTerms.steps.slice(0,3).map(s=>s.kind),['welcome','license','custom']);
  assert.equal(withTerms.steps[1].body,eula_templates.ko);
  await receive({type:'result',action:'save',ok:true});
  await click('choose:1');
  await click('remove');
  assert.equal(await btn('enable-eula').count(),1);
  await init('studio',{project:{...project,wizard_language:'en'}});
  await click('enable-eula');
  assert.equal(await body.inputValue(),eula_templates.en);
  await click('preview');
  await click('next');
  const agreement=btn('agree-license'), terms=page.locator('.license-text');
  assert(await agreement.isDisabled());
  assert(await btn('next').isDisabled());
  await terms.focus();
  await page.keyboard.press('End');
  await page.waitForSelector('[data-action=agree-license]:enabled');
  assert(!await agreement.isChecked() && await btn('next').isDisabled());
  await page.keyboard.press('Escape');

  // With a long agreement the scroll box must be reachable at minimum size.
  // Neither scrolling alone nor checking and then unchecking is consent.
  const termsSetup=structuredClone(project);
  Object.assign(termsSetup.app,{name:'RSI EULA Demo',publisher:'Example Studio'});
  Object.assign(termsSetup.theme,{chromeless:true,backdrop:'ferris'});
  termsSetup.steps.splice(1,0,withTerms.steps[1]);
  for(const layout of ['top','minimal','sidebar','poster']){
    termsSetup.theme.layout=layout;
    await page.setViewportSize({width:680,height:470});
    await init('wizard',{project:termsSetup,detection:fresh});
    await click('next');
    assert(await terms.evaluate(e=>e.scrollHeight>e.clientHeight && e.clientHeight>70));
    assert(await page.locator('.license-page').evaluate(e=>e.scrollHeight<=e.clientHeight+1),layout);
    assert(await agreement.isDisabled() && await btn('next').isDisabled());
    await terms.evaluate(e=>e.scrollTop=15);
    assert(await agreement.isDisabled());
    if(layout==='poster'){
      await page.setViewportSize({width:820,height:540});
      await page.mouse.move(10,10);
      await terms.evaluate(e=>e.scrollTop=0);
      await screenshot('eula');
    }
    await terms.evaluate(e=>e.scrollTop=e.scrollHeight);
    await page.waitForSelector('[data-action=agree-license]:enabled');
    assert(await btn('next').isDisabled());
    await agreement.check();
    assert(await btn('next').isEnabled());
    assert(await terms.evaluate(e=>e.scrollTop>0));
    if(layout==='poster') await screenshot('eula-accepted');
    await agreement.uncheck();
    assert(await btn('next').isDisabled());
    await agreement.check();
    await click('next');
    await click('previous');
    assert(await agreement.isChecked());
  }
  // Empty rendered text never counts as consent, even after variable expansion.
  const shortTerms=structuredClone(project);
  shortTerms.app.description='';
  shortTerms.steps.splice(1,0,{kind:'license',title:'약관',body:'{description}',next:''});
  await init('wizard',{project:shortTerms,detection:fresh});
  await click('next');
  assert(await agreement.isDisabled() && await btn('next').isDisabled());
  shortTerms.steps[1].body='설치 폴더 {directory}';
  await init('wizard',{project:shortTerms,detection:fresh});
  await click('next');
  assert(await agreement.isEnabled() && !await agreement.isChecked());
  await agreement.check();
  await advance(2);
  await page.locator('#location').fill('D:\\Notes');
  await page.waitForFunction(()=>messages.at(-1).action==='detect');
  await detected('D:\\Notes');
  await click('next');
  assert((await terms.innerText()).includes('D:\\Notes'));
  assert(!await agreement.isChecked() && await btn('next').isDisabled());

  // The final choice is offered only after a successful install, and the
  // host receives a boolean, never a name, a destination or an EXE path.
  const desktop=btn('desktop-shortcut');
  const restart=btn('restart-app');
  const startup=btn('startup');
  const shortcut={name:'RS Installer Studio',path:'rsi.exe',checked:true};
  const shortcutInstaller=structuredClone(studioSetup);
  shortcutInstaller.steps=shortcutInstaller.steps.filter(s=>['welcome','install','finish'].includes(s.kind));
  const finishReply=ok=>receive({type:'result',action:'finish',ok,message:ok?'':'<unsafe> Shortcut collision.'});
  const finishCount=()=>page.evaluate(()=>messages.filter(m=>m.action==='finish').length);
  const completed=async (offer,project=shortcutInstaller,startupOffer)=>{
    await init('wizard',{project,detection:fresh,directory:'C:\\Programs\\'+project.app.install_dir});
    assert.equal(await desktop.count(),0);
    await advance(project.steps.findIndex(s=>s.kind==='install'));
    assert.equal((await last()).action,'install');
    assert.equal(await desktop.count(),0);
    assert.equal(await startup.count(),0);
    await receive({type:'result',action:'install',ok:true,data:{desktop_shortcut:offer,startup:startupOffer}});
    await assertProgress(project.steps.length,project.steps.length,100);
    assert.equal(await restart.count(),0);
    assert.equal(await startup.count(),Number(!!startupOffer));
  };
  await page.setViewportSize({width:820,height:540});
  await completed(shortcut,studioSetup);
  assert(await page.getByRole('checkbox',{name:'바탕화면에 실행 아이콘 만들기'}).isChecked());
  await screenshot('desktop-shortcut');
  await click('next');
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:true});
  assert(await desktop.isDisabled() && await btn('next').isDisabled() && await btn('window-close').isDisabled());
  await receive({type:'close'});
  await page.keyboard.press('Escape');
  assert.equal(await finishCount(),1);
  await finishReply(false);
  await assertProgress(studioSetup.steps.length,studioSetup.steps.length,100);
  assert.match(await page.locator('.wizard-error').textContent(),/설치는 완료.*\n<unsafe>/);
  assert.equal(await page.locator('unsafe').count(),0);
  assert.equal(await btn('next').textContent(),'다시 시도');
  assert.equal(await btn('skip-shortcut').textContent(),'바로가기 설정 건너뛰기');
  await screenshot('desktop-shortcut-retry');
  assert(await desktop.isChecked() && await desktop.isEnabled() && await btn('next').isEnabled());
  await click('next');
  assert.equal(await finishCount(),2);
  assert.equal(await btn('skip-shortcut').count(),0);
  await finishReply(false);
  await desktop.uncheck();
  await click('next');
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:false});
  await finishReply(true);
  assert.deepEqual(await last(),{action:'quit'});
  await completed(null);
  assert.equal(await desktop.count(),0);
  await click('next');
  assert.deepEqual(await last(),{action:'quit'});

  // The final choice remains reachable even if custom finish text scrolls.
  const finishEn={...shortcutInstaller,wizard_language:'en',package_format:'msi',
    steps:english.steps.filter(s=>['welcome','install','finish'].includes(s.kind))};
  finishEn.steps.at(-1).body='Long finish message. '.repeat(100);
  await page.setViewportSize({width:680,height:470});
  await completed({...shortcut,checked:false},finishEn);
  assert(!await page.getByRole('checkbox',{name:'Create a desktop shortcut'}).isChecked());
  assert(await desktop.evaluate(box=>{
    const rect=box.closest('label').getBoundingClientRect();
    return rect.bottom<=innerHeight && rect.right<=document.querySelector('[data-action=next]').getBoundingClientRect().left;
  }));
  await desktop.check();
  await receive({type:'close'});
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:true});
  await finishReply(true);
  assert.deepEqual(await last(),{action:'quit'});
  await completed(shortcut);
  await desktop.uncheck();
  await click('window-close');
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:false});
  await finishReply(true);
  assert.deepEqual(await last(),{action:'quit'});

  // Even clearing the checkbox can fail (e.g. a stale receipt). After
  // either error, all exit routes must close without retrying any writes.
  for(const exit of ['skip-shortcut','window-close','escape','native-close']){
    const skip=exit==='skip-shortcut';
    await completed({...shortcut,checked:!skip},skip?finishEn:shortcutInstaller);
    await click('next');
    assert.deepEqual(await last(),{action:'finish',desktopShortcut:!skip});
    await finishReply(false);
    const before=await finishCount();
    if(skip){
      assert.equal(await btn('next').textContent(),'Retry');
      assert.equal(await btn('skip-shortcut').textContent(),'Skip shortcut');
      assert(await btn('skip-shortcut').evaluate(btn=>{
        const rect=btn.getBoundingClientRect();
        return rect.top>=0 && rect.bottom<=document.querySelector('.wizard footer').getBoundingClientRect().top;
      }));
      await screenshot('desktop-shortcut-skip');
    }
    if(exit==='escape') await page.keyboard.press('Escape');
    else if(exit==='native-close') await receive({type:'close'});
    else await click(exit);
    assert.deepEqual(await last(),{action:'quit'});
    assert.equal(await finishCount(),before);
  }

  // Only a successful maintenance operation that actually closed the app
  // offers restart. Neither the app path nor launch arguments come from JS.
  const maintained=async (project,detection,offer,restart_app,requested_mode=detection.action,startupOffer)=>{
    await init('wizard',{project,detection,requested_mode});
    if(requested_mode==='rollback') await click('agree-rollback');
    await advance(1+project.steps.findIndex(s=>s.kind==='install'));
    assert.equal((await last()).action,'install');
    assert.equal((await last()).mode,requested_mode);
    assert.equal(await restart.count(),0);
    await receive({type:'result',action:'install',ok:true,data:{desktop_shortcut:offer,restart_app,startup:startupOffer}});
    await assertProgress(project.steps.length+1,project.steps.length+1,100);
  };
  await maintained(shortcutInstaller,same,null,false);
  assert.equal(await restart.count(),0);
  await click('next');
  assert.deepEqual(await last(),{action:'quit'});
  await maintained(shortcutInstaller,older,shortcut,true);
  assert(await page.getByRole('checkbox',{name:'앱 다시 시작'}).isChecked());
  assert(await desktop.isChecked());
  await screenshot('restart-app');
  await click('next');
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:true,restartApp:true});
  assert(await restart.isDisabled() && await desktop.isDisabled() && await btn('next').isDisabled());
  const sent=await finishCount();
  await receive({type:'close'});
  await page.keyboard.press('Escape');
  assert.equal(await finishCount(),sent);
  await finishReply(true);
  assert.deepEqual(await last(),{action:'quit'});

  await maintained(finishEn,same,{...shortcut,checked:false},true,'reinstall');
  assert(await page.getByRole('checkbox',{name:'Restart app'}).isChecked());
  assert(!await desktop.isChecked());
  assert(await page.locator('.finish-options').evaluate(options=>{
    const next=document.querySelector('[data-action=next]').getBoundingClientRect();
    const labels=[...options.children].map(label=>label.getBoundingClientRect());
    return labels.length===2 && labels[0].bottom<=labels[1].top && labels.every(rect=>
      rect.top>=0 && rect.bottom<=innerHeight && rect.right<=next.left);
  }));
  await desktop.check();
  await restart.uncheck();
  await screenshot('restart-app-unchecked');
  await receive({type:'close'});
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:true,restartApp:false});
  await finishReply(true);

  await maintained(finishEn,newer,null,true);
  assert.equal(await desktop.count(),0);
  await click('next');
  assert.deepEqual(await last(),{action:'finish',restartApp:true});
  await finishReply(false);
  assert.match(await page.locator('.wizard-error').textContent(),/^Installation is complete/);
  assert.equal(await btn('next').textContent(),'Retry');
  assert(await restart.isChecked() && await restart.isEnabled());
  await restart.uncheck();
  await click('next');
  assert.deepEqual(await last(),{action:'finish',restartApp:false});
  await finishReply(true);
  assert.deepEqual(await last(),{action:'quit'});
  for(const exit of ['skip-finish','window-close','escape','native-close']){
    await maintained(shortcutInstaller,same,null,true);
    await click('next');
    await finishReply(false);
    const before=await finishCount();
    if(exit==='escape') await page.keyboard.press('Escape');
    else if(exit==='native-close') await receive({type:'close'});
    else await click(exit);
    assert.deepEqual(await last(),{action:'quit'});
    assert.equal(await finishCount(),before);
  }

  // Login startup is opt-in and independent of restarting once at Finish.
  const login={executable:'bin/My App.exe',args:['--background','My Folder']};
  await completed(null,shortcutInstaller,login);
  assert(!await page.getByRole('checkbox',{name:'시스템 실행시 자동으로 실행'}).isChecked());
  assert.equal(await startup.getAttribute('aria-description'),'bin/My App.exe "--background" "My Folder"');
  await click('next');
  assert.deepEqual(await last(),{action:'finish',startup:false});
  await finishReply(true);
  await completed(shortcut,shortcutInstaller,login);
  await screenshot('startup-fresh');
  await startup.check();
  await desktop.uncheck();
  await click('next');
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:false,startup:true});
  assert(await startup.isDisabled());
  await finishReply(false);
  assert(await startup.isChecked() && await startup.isEnabled());
  assert(!await desktop.isChecked());
  assert.equal(await btn('skip-finish').textContent(),'그대로 닫기');
  await startup.uncheck();
  await click('next');
  assert.deepEqual(await last(),{action:'finish',desktopShortcut:false,startup:false});
  await finishReply(true);
  for(const [installer,shot] of [[shortcutInstaller,'startup-finish'],[finishEn,'startup-english']]) {
    await maintained(installer,same,shortcut,true,'reinstall',{...login,checked:true});
    assert(await startup.isChecked() && await restart.isChecked() && await desktop.isChecked());
    if(installer===finishEn) assert(await page.getByRole('checkbox',{name:'Start at sign-in'}).isVisible());
    assert(await page.locator('.finish-options').evaluate(options=>{
      const next=document.querySelector('[data-action=next]').getBoundingClientRect();
      const labels=[...options.children].map(label=>label.getBoundingClientRect());
      return labels.length===3 && labels.every((rect,i)=>
        (!i || labels[i-1].bottom<=rect.top) && rect.bottom<=innerHeight && rect.right<=next.left)
        && options.scrollWidth<=options.clientWidth && options.scrollHeight<=options.clientHeight;
    }));
    await restart.uncheck();
    await screenshot(shot);
    await receive({type:'close'});
    assert.deepEqual(await last(),{action:'finish',desktopShortcut:true,startup:true,restartApp:false});
    await finishReply(true);
  }

  // A design canvas and a simulation can preview the choice without
  // changing the project or touching the desktop.
  await page.setViewportSize({width:1376,height:860});
  const beforePreview=await page.evaluate(()=>messages.length);
  const sample=structuredClone(project);
  sample.steps=shortcutInstaller.steps;
  sample.modules[0].target='bin/App.EXE';
  await init('studio',{project:sample});
  await click('choose:2');
  assert(await desktop.isChecked());
  await click('preview');
  await click('next');
  await desktop.waitFor();
  assert.equal(await restart.count(),0);
  await desktop.uncheck();
  await click('next');
  assert.equal(await page.evaluate(()=>messages.length),beforePreview);
  assert(await desktop.isChecked());
  assert.equal(await page.locator('#dirty').textContent(),'');
  for(const extra of [{services:[{path:'Bin\\app.exe'}]}, {settings:{files:['bin/app.exe']}},
    {modules:[...sample.modules,{...sample.modules[0],target:'second.exe',id:'second'}]},
    {modules:[...sample.modules,{...sample.modules[0],target:'other.exe',id:'other',selected:false,required:false}],
      shortcuts:[{name:'Optional',path:'other.exe',location:'desktop'}]}]){
    await init('studio',{project:{...sample,...extra}});
    await click('choose:2');
    assert.equal(await desktop.count(),0);
  }
  await init('studio',{project:shortcutInstaller});
  await click('choose:2');
  assert(await desktop.isChecked());
  assert.equal(await restart.count(),0);
  assert.equal(await startup.count(),0);

  // Templates edit JS text only. Never run authored code in a preview.
  await click('tab:script');
  await click('hook:startup');
  assert.match(await code.inputValue(),/function startup\(ctx\)[\s\S]+ctx\.executable[\s\S]+args: \[\]/);
  await click('undo');
  await page.locator('#startup-example').selectOption('background');
  await click('hook:startup');
  const background=await code.inputValue();
  assert.match(background,/args: \["--background"\]/);
  await screenshot('startup-script');
  await click('hook:startup');
  assert.equal(await code.inputValue(),background);
  await click('validate');
  assert.equal((await last()).script,background);
  await receive({type:'result',action:'validate',ok:true});
  await init('studio',{project:shortcutInstaller,script:'function startup (ctx) { throw new Error("do not run"); }'});
  await click('choose:2');
  assert(!await startup.isChecked());
  const beforeStartupPreview=await countMessages();
  await click('preview');
  await click('next');
  await startup.waitFor();
  assert.match(await startup.getAttribute('aria-description'),/미리 보기|Preview only/);
  await startup.check();
  await click('next');
  assert.equal(await countMessages(),beforeStartupPreview);
  assert(!await startup.isChecked());
  for(const flags of [{scope:'machine'},{package_format:'msi',msi_ignore_script:true}]) {
    await init('studio',{project:{...shortcutInstaller,...flags},script:background});
    await click('choose:2');
    assert.equal(await startup.count(),0);
    await click('tab:script');
    assert.equal(await btn('hook:startup').count(),0);
    assert.match(await page.locator('.startup-guide').textContent(),/현재 사용자|JavaScript 훅 제외/);
  }
  await init('studio',{project:shortcutInstaller});

  // An external WM_CLOSE (including an updater's shutdown request) closes
  // Studio during preview. Esc still goes back to the editor without quitting.
  await page.keyboard.press('F5');
  await page.locator('#wizard').waitFor();
  const beforeClose=await countMessages();
  await page.keyboard.press('Escape');
  assert.equal(await countMessages(),beforeClose);
  await page.keyboard.press('F5');
  await receive({type:'close'});
  assert.equal(await countMessages(),beforeClose+1);
  assert.deepEqual(await last(),{action:'quit'});
  await init('studio');
  await bind('steps.0.title').fill('Unsaved title');
  await page.keyboard.press('F5');
  const dirtyClose=await countMessages();
  await receive({type:'close'});
  assert.match(await page.locator('#prompt').innerText(),/저장하지 않은 변경 사항/);
  await page.locator('#prompt button[value=cancel]').click();
  await page.locator('#prompt').waitFor({state:'detached'});
  assert.equal(await countMessages(),dirtyClose);
  assert.equal(await bind('steps.0.title').inputValue(),'Unsaved title');
  assert.deepEqual(errors,[]);
}

(async()=>{
  const browser=await chromium.launch();
  try {await run(browser); console.log('Studio + wizard smoke tests passed');}
  finally {await browser.close();}
})().catch(error=>{console.error(error);process.exitCode=1});
