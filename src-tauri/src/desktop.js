// No input is interpreted as code. Focus only an instance still running.
ObjC.import('AppKit');
ObjC.import('CoreGraphics');
function run(argv) {
    const apps = $.NSWorkspace.sharedWorkspace.runningApplications;
    const rows = [];
    for (let i = 0; i < apps.count; i++) {
        const app = apps.objectAtIndex(i);
        if (app.activationPolicy !== 0) continue;
        const key = String(app.processIdentifier) + ':' + String(app.launchDate.timeIntervalSince1970);
        if (argv[0] === 'focus' && key === argv[1]) {
            if (!app.activateWithOptions(2)) throw Error('activation refused');
            // A successful activation request alone doesn't mean focus changed.
            for (let attempt = 0; attempt < 20; attempt++) {
                if ($.NSWorkspace.sharedWorkspace.frontmostApplication.processIdentifier === app.processIdentifier) {
                    return 'focused';
                }
                delay(0.05);
            }
            throw Error('application did not come to the front');
        }
        rows.push({key, pid: app.processIdentifier, label: ObjC.unwrap(app.localizedName)});
    }
    if (argv[0] === 'focus') throw Error('application is no longer running');
    if (argv[0] === 'apps') return JSON.stringify(rows);
    const windows = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(16, 0)));
    if (!Array.isArray(windows)) throw Error('WindowServer is unavailable');
    return JSON.stringify(windows.flatMap(w => {
        const app = rows.find(r => r.pid === w.kCGWindowOwnerPID);
        if (!app || w.kCGWindowLayer !== 0) return [];
        return [{key: app.key, label: app.label + ' — ' + (w.kCGWindowName || '#' + w.kCGWindowNumber)}];
    }));
}
