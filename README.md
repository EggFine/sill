# Sill

Windows 工具箱。Rust + GPUI Kit + [neo-ui](https://github.com/EggFine/neo-ui)。

> [!NOTE]
> 还在早期开发，暂时没有安装包，需要自己编译。它会修改注册表，修改前会备份，可以还原。

## 现状

| 工具 | 查看状态 | 切换与还原 |
| :-- | :-- | :-- |
| 右键菜单（Windows 11 新菜单 / 经典菜单） | 可用 | 可用 |
| 打开文件警告（打开下载的、没有签名的程序时的询问） | 可用 | 可用 |

## 结构

| crate | 内容 |
| :-- | :-- |
| `crates/core` | 每个工具一个模块：检测、应用、还原。不依赖界面 |
| `crates/cli` | 命令行 `sill-cli` |
| `crates/app` | 桌面程序 `sill` |

## 修改系统的方式

- 修改前先备份原值，还原时写回同样的类型和内容。备份在注册表的 `Software\Sill\Backup`：改整台电脑的设置时在 `HKLM`，改当前用户的设置时在 `HKCU`；还原后自动删除。
- 需要管理员权限时，程序以管理员身份再启动自己一次，只做一个写死的步骤，然后退出。
- 重启资源管理器前先询问，重启后重新打开原来的文件夹。

## 开发

需要 Rust 1.100 以上、MSVC 和 Windows SDK。在 PowerShell 或 CMD 里运行：

```powershell
cargo run -p sill                                  # 打开程序
cargo run -p sill -- --lang=en --dark --page=about # 指定语言、明暗和页面
cargo run -p sill-cli -- status                    # 命令行查看状态
cargo run -p sill-cli -- context-menu classic      # 切换菜单：classic 或 modern
cargo run -p sill-cli -- open-warning quiet        # 打开下载的程序时：quiet 不问，ask 询问
cargo run -p sill-cli -- restart-explorer          # 重启资源管理器，并重新打开文件夹
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build -p sill --profile dist                 # 发布版，在 target/dist
```

在 Git Bash 里编译时，它自带的 `/usr/bin/link` 会挡住 MSVC 的 `link.exe`，链接会失败；换用 PowerShell，或把 MSVC 的 `bin` 目录放到 PATH 最前面。

## 许可证

[GPL-3.0-only](LICENSE)。Copyright (C) 2026 EggFine。
