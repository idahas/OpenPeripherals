const { app, BrowserWindow, ipcMain } = require('electron');
const path = require('path');
const fs = require('fs');

const LOGITECH = 0x046d;

// Equalizer APO: write openperipherals.txt into its config folder
const apoDir = () => path.join(process.env.ProgramFiles || 'C:\\Program Files', 'EqualizerAPO', 'config');
function includedFile(d) {
  try {
    const config = fs.readFileSync(path.join(d, 'config.txt'), 'utf8');
    if (/^\s*Include:\s*openperipherals\.txt\s*$/im.test(config)) return 'openperipherals.txt';
    if (/^\s*Include:\s*openheadset\.txt\s*$/im.test(config)) return 'openheadset.txt';
  } catch { /* No readable config yet. */ }
  return null;
}
ipcMain.handle('apo:write', (_e, text) => {
  const d = apoDir();
  try {
    if (!fs.existsSync(d)) return { ok: false, error: 'Equalizer APO was not found in ' + d + '. Install it and enable it for your headset in its Configurator.' };
    const active = includedFile(d);
    const p = path.join(d, active || 'openperipherals.txt');
    fs.writeFileSync(p, String(text));
    return { ok: true, path: p, included: !!active };
  } catch (e) {
    return { ok: false, error: (e.code === 'EPERM' || e.code === 'EACCES') ? 'Windows blocked writing to ' + d + '. Run OpenPeripherals as administrator once, or give your user modify rights on that folder.' : e.message };
  }
});
ipcMain.handle('apo:include', () => {
  if (includedFile(apoDir())) return { ok: true };
  try { fs.appendFileSync(path.join(apoDir(), 'config.txt'), '\r\nInclude: openperipherals.txt\r\n'); return { ok: true }; }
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
