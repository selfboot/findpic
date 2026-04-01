const { app, BrowserWindow, dialog, ipcMain, net, protocol, shell } = require("electron");
const fs = require("node:fs");
const path = require("node:path");
const { spawn } = require("node:child_process");
const { pathToFileURL } = require("node:url");

let mainWindow = null;

const projectRoot = path.resolve(__dirname, "..");
const isDev = !app.isPackaged;
const shouldOpenDevTools = process.env.FINDPIC_OPEN_DEVTOOLS === "1";
const assetProtocol = "findpic-file";
const macPkgConfigPath = "/opt/homebrew/lib/pkgconfig:/opt/homebrew/opt/opencv/lib/pkgconfig";

function createWindow() {
  mainWindow = new BrowserWindow({
    width: 1460,
    height: 940,
    minWidth: 1180,
    minHeight: 760,
    backgroundColor: "#eef3f6",
    autoHideMenuBar: true,
    titleBarStyle: process.platform === "darwin" ? "hiddenInset" : "default",
    webPreferences: {
      preload: path.join(__dirname, "preload.cjs"),
      contextIsolation: true,
      nodeIntegration: false
    }
  });

  if (isDev) {
    mainWindow.loadURL("http://127.0.0.1:5173");
    if (shouldOpenDevTools) {
      mainWindow.webContents.openDevTools({ mode: "detach" });
    }
  } else {
    mainWindow.loadFile(path.join(projectRoot, "ui-dist", "index.html"));
  }
}

function toAssetUrl(targetPath) {
  if (!targetPath) {
    return "";
  }
  return `${assetProtocol}://${encodeURIComponent(targetPath)}`;
}

function registerAssetProtocol() {
  protocol.handle(assetProtocol, (request) => {
    const prefix = `${assetProtocol}://`;
    const encodedPath = request.url.startsWith(prefix)
      ? request.url.slice(prefix.length)
      : "";
    const filePath = decodeURIComponent(encodedPath);
    return net.fetch(pathToFileURL(filePath).toString());
  });
}

function resolveBackendInvocation() {
  if (app.isPackaged) {
    const binaryName = process.platform === "win32" ? "findpic-cli.exe" : "findpic-cli";
    return {
      command: path.join(process.resourcesPath, "bin", binaryName),
      args: ["search"],
      mode: "packaged"
    };
  }

  if (process.env.FINDPIC_DEV_BACKEND === "cargo") {
    return cargoBackendInvocation();
  }

  const directCandidates = [
    path.join(projectRoot, "target", "debug", "findpic-cli"),
    path.join(projectRoot, "target", "release", "findpic-cli"),
    path.join(projectRoot, "target", "debug", "findpic-cli.exe"),
    path.join(projectRoot, "target", "release", "findpic-cli.exe")
  ];

  if (process.env.FINDPIC_DEV_BACKEND === "binary") {
    return resolveBinaryInvocation(directCandidates);
  }

  const latestSourceMtime = latestBackendSourceMtime(projectRoot);
  const freshBinary = resolveBinaryInvocation(
    directCandidates.filter((candidate) => {
      if (!fs.existsSync(candidate)) {
        return false;
      }
      return fs.statSync(candidate).mtimeMs >= latestSourceMtime;
    })
  );
  if (freshBinary) {
    return freshBinary;
  }

  return cargoBackendInvocation();
}

function resolveBinaryInvocation(candidates) {
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return {
        command: candidate,
        args: ["search"],
        mode: "binary"
      };
    }
  }
  return cargoBackendInvocation();
}

function cargoBackendInvocation() {
  return {
    command: "cargo",
    args: ["run", "--quiet", "--bin", "findpic-cli", "--", "search"],
    mode: "cargo"
  };
}

function latestBackendSourceMtime(root) {
  let latest = 0;
  const queue = [
    path.join(root, "Cargo.toml"),
    path.join(root, "Cargo.lock"),
    path.join(root, "src")
  ];

  while (queue.length > 0) {
    const current = queue.pop();
    if (!current || !fs.existsSync(current)) {
      continue;
    }

    const stat = fs.statSync(current);
    if (stat.isDirectory()) {
      for (const entry of fs.readdirSync(current)) {
        queue.push(path.join(current, entry));
      }
      continue;
    }

    if (!current.endsWith(".rs") && !current.endsWith("Cargo.toml") && !current.endsWith("Cargo.lock")) {
      continue;
    }
    latest = Math.max(latest, stat.mtimeMs);
  }

  return latest;
}

function forwardLineChunks(stream, onLine) {
  let buffer = "";
  stream.on("data", (chunk) => {
    buffer += chunk.toString();
    const lines = buffer.split(/\r?\n/);
    buffer = lines.pop() ?? "";
    for (const line of lines) {
      const trimmed = line.trim();
      if (trimmed) {
        onLine(trimmed);
      }
    }
  });
  stream.on("end", () => {
    const trimmed = buffer.trim();
    if (trimmed) {
      onLine(trimmed);
    }
  });
}

function runBackendSearch(payload) {
  const invocation = resolveBackendInvocation();
  const backendCwd = resolveBackendCwd(invocation);
  if (invocation.mode === "cargo") {
    mainWindow?.webContents.send(
      "search:log",
      "正在准备检索核心，首次构建或刚修改代码后会稍慢。"
    );
  } else if (invocation.mode === "binary") {
    mainWindow?.webContents.send("search:log", "已启动检索核心（已编译版本）。");
  } else if (invocation.mode === "packaged") {
    mainWindow?.webContents.send("search:log", "已启动检索核心。");
  }

  if (invocation.mode !== "cargo" && !fs.existsSync(invocation.command)) {
    return Promise.resolve({
      success: false,
      error: `检索核心文件不存在：${invocation.command}`
    });
  }

  return new Promise((resolve, reject) => {
    let settled = false;

    const safeResolve = (value) => {
      if (!settled) {
        settled = true;
        resolve(value);
      }
    };

    const safeReject = (reason) => {
      if (!settled) {
        settled = true;
        reject(reason);
      }
    };

    const child = spawn(invocation.command, invocation.args, {
      cwd: backendCwd,
      env: buildBackendEnv(invocation),
      stdio: ["pipe", "pipe", "pipe"]
    });

    let stdout = "";
    let stderr = "";

    child.stdout.on("data", (chunk) => {
      stdout += chunk.toString();
    });

    forwardLineChunks(child.stderr, (line) => {
      stderr += `${line}\n`;
      mainWindow?.webContents.send("search:log", line);
    });

    child.on("error", (error) => {
      safeResolve({
        success: false,
        error: `无法启动检索核心：${error.message || String(error)}`
      });
    });

    child.on("close", (code) => {
      if (code !== 0) {
        const message = stderr.trim().split(/\r?\n/).pop() || "Rust backend exited unexpectedly.";
        safeResolve({
          success: false,
          error: message
        });
        return;
      }

      try {
        safeResolve(JSON.parse(stdout));
      } catch (error) {
        safeResolve({
          success: false,
          error: `无法解析检索结果：${error.message || String(error)}`
        });
      }
    });

    child.stdin.write(JSON.stringify(payload));
    child.stdin.end();
  });
}

function resolveBackendCwd(invocation) {
  if (invocation.mode === "cargo") {
    return projectRoot;
  }

  if (invocation.command && fs.existsSync(invocation.command)) {
    return path.dirname(invocation.command);
  }

  return app.isPackaged ? process.resourcesPath : projectRoot;
}

function buildBackendEnv(invocation) {
  const env = { ...process.env };
  if (process.platform === "darwin") {
    env.PKG_CONFIG_PATH = env.PKG_CONFIG_PATH
      ? `${macPkgConfigPath}:${env.PKG_CONFIG_PATH}`
      : macPkgConfigPath;
  }

  if (process.platform === "win32" && invocation?.command) {
    const binaryDir = path.dirname(invocation.command);
    env.PATH = env.PATH ? `${binaryDir};${env.PATH}` : binaryDir;
  }

  return env;
}

app.whenReady().then(() => {
  registerAssetProtocol();
  createWindow();

  app.on("activate", () => {
    if (BrowserWindow.getAllWindows().length === 0) {
      createWindow();
    }
  });
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin") {
    app.quit();
  }
});

ipcMain.handle("dialog:pick-source-folder", async () => {
  const result = await dialog.showOpenDialog(mainWindow, {
    properties: ["openDirectory"]
  });
  return result.canceled ? null : result.filePaths[0];
});

ipcMain.handle("dialog:pick-query-images", async () => {
  const result = await dialog.showOpenDialog(mainWindow, {
    properties: ["openFile", "multiSelections"],
    filters: [
      {
        name: "Images",
        extensions: ["png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff"]
      }
    ]
  });
  return result.canceled ? [] : result.filePaths;
});

ipcMain.handle("shell:open-path", async (_event, targetPath) => {
  if (!targetPath) {
    return false;
  }
  const result = await shell.openPath(targetPath);
  if (result) {
    throw new Error(result);
  }
  return true;
});

ipcMain.handle("search:run", async (_event, payload) => {
  try {
    return await runBackendSearch(payload);
  } catch (error) {
    return {
      success: false,
      error: error instanceof Error ? error.message : String(error)
    };
  }
});

ipcMain.handle("asset:to-url", async (_event, targetPath) => {
  return toAssetUrl(targetPath);
});
