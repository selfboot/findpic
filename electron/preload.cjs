const { contextBridge, ipcRenderer } = require("electron");

contextBridge.exposeInMainWorld("findpic", {
  pickSourceFolder: () => ipcRenderer.invoke("dialog:pick-source-folder"),
  pickQueryImages: () => ipcRenderer.invoke("dialog:pick-query-images"),
  runSearch: (payload) => ipcRenderer.invoke("search:run", payload),
  openPath: (targetPath) => ipcRenderer.invoke("shell:open-path", targetPath),
  toFileUrl: async (targetPath) => ipcRenderer.invoke("asset:to-url", targetPath),
  onLog: (callback) => {
    const listener = (_event, line) => callback(line);
    ipcRenderer.on("search:log", listener);
    return () => ipcRenderer.removeListener("search:log", listener);
  }
});
