// 동기식 설치 훅입니다. 예외가 발생하면 설치를 중단합니다.
function beforeInstall(ctx) {
  log(ctx.app.name + ' ' + ctx.app.version + ' 설치 시작');
}

function afterModule(ctx) {
  log(ctx.module + ' 준비 완료');
}

function afterInstall(ctx) {
  // writeFile('config/version.txt', ctx.app.version);
  log('설치 파일 준비 완료');
}

function beforeUninstall(ctx) {
  log(ctx.app.name + ' 제거 시작');
}
