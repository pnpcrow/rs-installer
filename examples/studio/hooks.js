function beforeInstall(ctx) {
  log(ctx.app.name + ' ' + ctx.app.version);
}

function afterModule(ctx) {
  const guide = ctx.module === 'guide';
  if (ctx.language === 'en') {
    log(guide ? 'User guide ready.' : 'Studio ready.');
  } else {
    log(guide ? '설명서를 준비했습니다.' : 'Studio를 준비했습니다.');
  }
}

function afterInstall(ctx) {
  writeIni('build-info.ini', {
    Setup: { version: ctx.app.version, architecture: ctx.arch, modules: ctx.modules.join(',') }
  });
}

function beforeUninstall(ctx) {
  log(ctx.language === 'en' ? 'Checking installed Studio files.' : '설치한 Studio 파일을 확인하고 있습니다.');
}
