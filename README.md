# FindPic

`FindPic` 现在采用两层结构：

- 前端：`Electron + React + TypeScript`
- 检索核心：`Rust CLI + OpenCV`

这样做的目的很直接：

- UI 可以做成更现代的桌面应用风格
- 中文界面和中文字体显示正常
- macOS 上开发调试顺手
- Windows 上可以打出安装包，适合长期稳定使用

## 主要能力

- 选择一个素材目录
- 添加一张或多张查询图片
- 查询图如果是拼接图，会自动拆成多个候选分块
- 在素材目录里检索相似原图
- 展示结果卡片、预览图、命中次数、相似度和命中分块

## 开发启动

先安装 Rust 和 Node.js，然后在项目根目录执行：

```bash
npm install
npm run dev
```

如果你在 macOS 上本地开发，还需要先安装 OpenCV：

```bash
brew install opencv
```

开发模式下：

- React 界面跑在 Vite
- Electron 负责桌面窗口
- Rust 检索核心通过 `findpic-cli` 调用
- Electron 会自动补上 macOS 下的 OpenCV `PKG_CONFIG_PATH`

## 后端单独检查

```bash
cargo check --bin findpic-cli
```

在 macOS 上如果你手动执行 `cargo` 命令，也可以显式带上：

```bash
PKG_CONFIG_PATH=/opt/homebrew/lib/pkgconfig:/opt/homebrew/opt/opencv/lib/pkgconfig cargo check --bin findpic-cli
```

## macOS 打包

```bash
npm run dist:mac
```

输出目录：

```text
release/
```

## 在 macOS 上构建 Windows 版本

### 1. 安装 Windows GNU 交叉编译工具链

```bash
brew install mingw-w64
rustup target add x86_64-pc-windows-gnu
```

### 2. 如果要直接在 mac 上生成 Windows 安装包，建议额外安装 Wine

```bash
brew install --cask wine-stable
```

### 3. 构建

```bash
npm run dist:win
```

这一步会做两件事：

- 先把 Rust 核心编译成 `findpic-cli.exe`
- 再用 Electron Builder 生成 Windows `nsis` 安装包和 `portable` 版本

说明：

- 本地在 mac 上直接出 Windows 安装包，通常可行，但依赖 `wine` 环境
- 更稳定的交付方式仍然是使用 GitHub Actions 的 Windows runner

## GitHub Actions 打 Windows 安装包

项目内已经提供了工作流：

- `.github/workflows/windows-release.yml`

推到 GitHub 后运行它，会在 Windows 环境里输出：

- `FindPic-*.exe` portable 版本

这条工作流现在会自动：

- 用 Chocolatey 安装 `llvm` 和 `opencv`
- 自动探测 OpenCV 的 `include/lib/bin` 目录并设置 `OPENCV_*` 环境变量
- 在打包前把 `findpic-cli.exe` 依赖的 OpenCV `*.dll` 一起复制到 `bundle/bin`
- 用 `electron-builder --win portable` 产出可直接双击运行的 Windows 包

如果你在 Windows 本机手动构建，也可以先安装：

```powershell
choco install llvm opencv -y
./scripts/setup-opencv-windows.ps1
npm ci
npm run dist:win:portable:ci
```

## 关键目录

- `electron/`: Electron 主进程和 preload
- `ui/src/`: React 界面
- `src/bin/findpic_cli.rs`: Rust CLI 入口
- `src/search.rs`: 搜索聚合
- `src/segment.rs`: 拼接图分块
- `src/opencv_match.rs`: OpenCV 特征匹配验证
- `src/indexer.rs`: 素材索引

## 说明

仓库里已经移除了旧的 Rust 原生 GUI 代码，当前唯一保留的桌面界面实现是：

- `Electron + React + TypeScript`
