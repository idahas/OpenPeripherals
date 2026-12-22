const { app, BrowserWindow, ipcMain } = require('electron');
const path = require('path');
const fs = require('fs');

const LOGITECH = 0x046d;

// Equalizer APO: write openheadset.txt into its config folder
const apoDir = () => path.join(process.env.ProgramFiles || 'C:\\Program Files', 'EqualizerAPO', 'config');
const included = (d) => { try { return /^\s*Include:\s*openheadset\.txt/im.test(fs.readFileSync(path.join(d, 'config.txt'), 'utf8')); } catch { return false; } };
ipcMain.handle('apo:write', (_e, text) => {
  const d = apoDir();
  try {
    if (!fs.existsSync(d)) return { ok: false, error: 'Equalizer APO was not found in ' + d + '. Install it and enable it for your headset in its Configurator.' };
    const p = path.join(d, 'openheadset.txt');
    fs.writeFileSync(p, String(text));
    return { ok: true, path: p, included: included(d) };
  } catch (e) {
    return { ok: false, error: (e.code === 'EPERM' || e.code === 'EACCES') ? 'Windows blocked writing to ' + d + '. Run OpenHeadset as administrator once, or give your user modify rights on that folder.' : e.message };
  }
});
ipcMain.handle('apo:include', () => {
  try { fs.appendFileSync(path.join(apoDir(), 'config.txt'), '\r\nInclude: openheadset.txt\r\n'); return { ok: true }; }
  catch (e) { return { ok: false, error: e.message }; }
});

function createWindow() {
  const win = new BrowserWindow({
    width: 820, height: 900, backgroundColor: '#14161a',
    webPreferences: { contextIsolation: true, sandbox: true, preload: path.join(__dirname, 'preload.js') }
  });
  win.removeMenu();
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));

  const ses = win.webContents.session;
  // Allow WebHID for our own page and grant every HID interface up front,
  // so getDevices() returns all interfaces of the receiver without a chooser.
  ses.setPermissionCheckHandler((_wc, permission) => permission === 'hid' || permission === 'media');
  ses.setPermissionRequestHandler((_wc, permission, cb) => cb(permission === 'hid' || permission === 'media'));
  ses.setDevicePermissionHandler((d) => d.deviceType === 'hid');
  // Replace the browser chooser: pick the first Logitech interface automatically.
  ses.on('select-hid-device', (event, details, callback) => {
    event.preventDefault();
    const match = details.deviceList.find((d) => d.vendorId === LOGITECH);
    callback(match ? match.deviceId : '');
  });

  win.loadFile(path.join(__dirname, 'index.html'));
}

app.whenReady().then(createWindow);
app.on('window-all-closed', () => app.quit());
