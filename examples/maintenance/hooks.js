// Run these two releases in either order. See docs/maintenance.md.
function afterInstall(ctx) {
    const prefs = ctx.app.version === '1.0.0'
        ? { theme: 'light' }
        : { schema: 2, palette: 'light' };
    writeFile('settings.json', JSON.stringify(prefs, null, 2));
    writeFile('version.txt', ctx.app.version);
}

function migrateSettings(ctx) {
    const text = ctx.settings['settings.json'];
    if (!text || ctx.app.version !== '2.0.0') return;
    const prefs = JSON.parse(text);
    // A rollback keeps the newer format. A second update must be safe.
    if (prefs.schema === 2 || !Object.hasOwn(prefs, 'theme')) return;
    prefs.palette = prefs.theme;
    delete prefs.theme;
    prefs.schema = 2;
    writeFile('settings.json', JSON.stringify(prefs, null, 2));
}
