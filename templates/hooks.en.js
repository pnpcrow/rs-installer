// Synchronous hooks. Throw an error to stop the installation.
function beforeInstall(ctx) {
  log('Installing ' + ctx.app.name + ' ' + ctx.app.version);
}

function afterModule(ctx) {
  log('Prepared ' + ctx.module);
}

function afterInstall(ctx) {
  // writeFile('config/version.txt', ctx.app.version);
  log('All files prepared');
}

function beforeUninstall(ctx) {
  log('Uninstalling ' + ctx.app.name);
}
