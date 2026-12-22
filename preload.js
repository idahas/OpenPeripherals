const { contextBridge, ipcRenderer } = require('electron');
contextBridge.exposeInMainWorld('apo', {
  write: (text) => ipcRenderer.invoke('apo:write', text),
  include: () => ipcRenderer.invoke('apo:include')
});
