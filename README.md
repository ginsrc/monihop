<p align="center">
  <img src="assets/brand/monihop-mark.png" width="88" height="88" alt="MoniHop 双屏箭头图标">
</p>

# MoniHop（跃屏）

在 Windows 11 的扩展桌面上，MoniHop 可以把一扇窗口送到另一块屏，把它临时借回来，或只向会议屏展示这扇窗口。

**MoniHop 2.0.0 · 标准版**　适用于 Windows 11 x64。投屏需要独立的扩展屏。

## 选择安装方式

两种发行包都运行同一个标准版，适用于 Windows 11 x64。下表以 2.0.0 为例，实际可下载的版本和文件以 [GitHub Releases](https://github.com/ginsrc/monihop/releases) 为准。

| 发行包 | 使用方式 |
| --- | --- |
| `MoniHop-2.0.0-Windows-x64-Installer.exe` | 按向导安装到当前用户目录，无需管理员权限，从开始菜单打开 |
| `MoniHop-2.0.0-Windows-x64-Portable.zip` | 完整解压到可写文件夹，双击其中的 `MoniHop.exe` |

从源码运行请看下方的[构建步骤](#从源码运行)。

**从 1.x 升级**　请先备份设置，在旧版中关闭开机启动（含管理员启动）并从托盘退出，再从 [GitHub Releases](https://github.com/ginsrc/monihop/releases/latest) 手动下载。安装版请确认原安装目录，便携版请解压到新文件夹。详见[升级说明](docs/public/user-guide.md#检查更新)。

## 第一次使用

1. 用 `Win + P` 选择「扩展」。
2. 单击任务栏通知区域的 MoniHop 图标，打开简约面板。顶部可切到完整面板。找不到图标时，展开「显示隐藏的图标」。
3. 第一次试用时，在主屏打开一份空白文档，输入几行可以公开的文字。核对面板上的应用名和屏幕排列，点应用名可以换窗口。

| 想做什么 | 最短操作 |
| --- | --- |
| 送窗口 | 拖动窗口标题栏，滑入「投放」，在目标屏上松手。想分屏时可继续滑到布局项 |
| 借窗口 | 向内拉主屏侧边把手，或在接收屏按 `Alt + J`。用完可送回原位，也可留在这里 |
| 跳鼠标 | 按 `Ctrl + Alt + M` 跳到下一屏，窗口和键盘焦点保持不变 |
| 演示 | 在「同步整窗」中选择会议屏和窗口，点「立即投屏」，继续在本机操作 |

在「设置 → 浮窗与入口」可为每块屏开启悬浮图标。图标可沿四边停靠，借窗把手可沿侧边上下拖动。快捷键可在「快捷键管理」修改。

## 会议演示与隐私

「同步整窗」按比例显示所选窗口。「移至大屏」会临时移动原窗口。「框选区域」只展示选中的部分。选择「智能匹配分辨率」时，程序可能临时调整所选窗口和会议屏，结束时会尝试还原。

**同一窗口中的其他标签页和工作表也可能被观众看到。** 请把敏感内容放到另一扇窗口。收起面板后投屏仍会继续，临时隐藏画面可点「遮屏」，结束会议请点「结束投屏」。系统通知和其他置顶程序仍可能盖住会议屏。

[完整操作说明](docs/public/user-guide.md)涵盖设置、拖窗、借窗、三种演示方式及故障处理。

## 检查更新

在「设置 → 关于与诊断」中点「检查更新」。发现更高的正式版后，点「下载更新」。MoniHop 只下载与当前安装方式匹配的文件，并核对 GitHub 提供的 SHA-256 摘要。

结束预览、投屏和借窗后，安装版点「启动安装」，按向导完成升级。便携版点「重启并更新」。详见[更新说明与故障处理](docs/public/user-guide.md#检查更新)。

## 从源码运行

准备 Rust stable 的 `x86_64-pc-windows-msvc` 工具链、Visual Studio Build Tools 的 C++ 桌面开发工具和 Windows SDK。首次构建需要下载 `Cargo.lock` 锁定的依赖。在仓库根目录用 PowerShell 运行下列命令。

```powershell
cargo build --release --locked
& .\target\release\monihop-rust.exe --panel
```

省略 `--panel` 时默认驻留托盘，`--quick` 可直接打开简约面板。

## 源码导航

| 入口 | 主要职责 |
| --- | --- |
| `src/main.rs`、`src/app/` | 程序入口、应用状态和事件处理 |
| `src/ui/` | `panel/` 面板、`overlay/` 桌面浮层、`settings/` 设置界面 |
| `src/windowing/`、`src/input/` | 窗口投放与借还、拖拽、快捷键和鼠标跨屏 |
| `src/presentation/` | 单窗捕获、画面输出和演示控制 |
| `src/platform/`、`src/config/` | Windows 系统接口和本地偏好设置 |
| `src/update/` | 检查正式版、校验发行文件和发起更新 |
| `tests/` | 独立渲染测试与测试用模拟窗口 |

单元测试与对应模块放在一起。源码仓库的 `CHANGELOG.md` 记录版本变化。

## 测试与打包

```powershell
cargo test --locked --all-targets -- --test-threads=1
powershell -NoProfile -ExecutionPolicy Bypass -File .\packaging\build.ps1
```

脚本默认在 `target/packages/` 生成便携 ZIP 和对应的 `.sha256` 文件。加 `-WithInstaller` 可同时构建安装器及其校验文件。构建安装器需要 Inno Setup 7，若 `ISCC.exe` 未加入 PATH，可用 `-InnoCompiler` 指定完整路径。脚本不会安装编译工具或发布到 GitHub。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\packaging\build.ps1 -WithInstaller
```

依赖已缓存时可追加 `-Offline`。要验证渲染和真实桌面交互，请看[桌面验证说明](docs/public/user-guide.md#从源代码验证)。

## 反馈与许可

[反馈问题](https://github.com/ginsrc/monihop/issues)时请附上系统版本、屏幕排列与缩放比例、操作步骤及错误提示。截图请先遮住个人资料。

[MIT License](LICENSE) · [第三方许可](THIRD-PARTY-NOTICES.txt) · Copyright (c) 2026 ginsrc
