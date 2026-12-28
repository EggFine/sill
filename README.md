# Sill

轻量的 Windows 工具箱，用 Rust、GPUI Kit 和 [neo-ui](https://github.com/EggFine/neo-ui) 构建。支持中文、英文和明暗主题。

## 下载和使用

正式版可从 [GitHub Releases](https://github.com/EggFine/sill/releases) 下载。试用预览版时，在 [Windows 构建记录](https://github.com/EggFine/sill/actions/workflows/windows.yml) 中选取通过检查的版本，登录 GitHub 后下载 **Sill-windows-x64**。解压后运行 `sill.exe` 打开桌面程序。命令行工具为 `sill-cli.exe`。压缩包附带两个程序的 SHA-256 校验值、说明和许可证。

Sill 1.6 面向 Windows 11 x64。首次使用时建议从首页的只读检查开始。程序平时以普通用户权限运行，设置需要管理员授权时才会单独询问。删除程序不会自动还原系统设置，请先在「我的修改」中还原需要撤销的项目。

| 页面 | 功能 |
| --- | --- |
| 快捷操作 | 系统托盘、常用入口和六个可配置的全局快捷键 |
| 首页 | 固定一份方案，启动时核对设置，搜索并收藏功能，查看修改时间线 |
| 个性化 | 桌面图标、任务栏、系统及应用外观、鼠标加速，共 14 项设置 |
| 资源管理器 | 显示文件扩展名、显示隐藏文件、默认打开「此电脑」、在主页显示最近使用的文件 |
| 资源管理器增强 | 导航窗格、移动盘去重、默认视图、下载分组、完整路径和四个经典菜单扩展 |
| 右键菜单 | 切换 Windows 11 新菜单和经典菜单，显示生效范围，按需重启资源管理器 |
| 打开文件警告 | 显示下载程序的询问状态，区分部分生效和系统策略管理 |
| 减少打扰 | 预览清爽预设，分组调整开始菜单、搜索、系统提示和推广通知 |
| 声音管理 | 切换播放设备、调整主音量和应用音量，按会话还原 |
| 窗口布局 | 找回离屏窗口，保存三组布局，预览跨屏移动，撤销位置变更 |
| 设备联动 | 按连接的显示器和播放设备推荐场景，点击后预览 |
| 场景模式 | 保存本机的窗口位置、播放设备、主音量和主题，预览切换并逐次撤销 |
| 文件工具 | 查询占用、检查长路径、计算 SHA-256 和比较文件 |
| 启动项管理 | 查看登录启动项、文件路径和缺失文件，禁用并还原个人启动项 |
| 我的方案 | 保存常用设置，导入或导出 JSON，对比本机并按需应用 |
| 我的修改 | 查看原值、当前值和权限范围，逐项还原或确认后批量还原 |
| 关于 | 检查正式版更新，可选自动下载和校验便携包 |

> [!WARNING]
> 建议保留 Windows 的打开文件警告。跳过警告会让来自未知发布者的 .exe、.msi、.bat 和 .cmd 文件也能直接运行。界面会要求额外确认，系统策略管理的选项不可更改。

## 首页与搜索

在「我的方案」保存一份偏好，再回到首页选中它。每次启动或刷新首页时会显示 Windows 版本、差异、冲突、策略限制和读取问题。点「查看差异」后选择需要应用的项目，程序不会自动覆盖 Windows 设置。差异表示当前状态与方案不同，无法据此推断是哪次更新造成的。

按 Ctrl+K 打开全局搜索，输入“自启”“后缀”“广告”等关键词，按 Enter 打开首项。搜索结果右侧的书签可固定常用入口。最近修改只记录时间、项目和操作，最多保留 50 条。清空记录不会删除备份。命令行可用 sill-cli home pin Office、sill-cli home、sill-cli history。

## 快捷操作

「快捷操作」可打开搜索、场景、音量、窗口或文件工具，也可以为这些入口和面板自身设置全局快捷键。组合两个以上的 Ctrl、Alt、Shift 与一个字母、数字或 Space，例如 Ctrl+Alt+S。留空后保存即可停用。重复组合会被拒绝，注册失败时会尝试恢复原快捷键。快捷键仅在 Sill 运行时有效，不会直接应用修改。

托盘与全局快捷键默认关闭。勾选托盘并保存后，用「隐藏到托盘」收起窗口。点击托盘图标打开快捷操作，右键选择工具或退出。正常关闭窗口仍会退出。Sill 不会自动加入登录启动项。

## 版本更新

「关于」提供手动检查。默认关闭自动检查，启用后在桌面程序启动时连接 GitHub Releases。仅接受 EggFine/sill 的正式版本和对应的 x64 压缩包。新版本下载到 %LOCALAPPDATA%\Sill\Updates，显示在标题栏。程序按 GitHub 提供的大小和 SHA-256 校验，为新下载的 ZIP 写入 Windows 网络来源标记，不会覆盖已有文件。自动下载需要本地目录支持 NTFS 数据流和硬链接。校验值用于确认下载完整性，不能替代作者数字签名。

点击「定位压缩包」，将它解压到新目录。退出旧版并从新目录运行即可。保留旧目录便于回退。需要手动更新时也可从 GitHub 发布页下载。尚无正式版、GitHub 限流、无网络或校验失败时，现有程序可以继续使用。

    sill-cli updates
    sill-cli updates download --confirm

## 个性化

在「个性化」里跨分组选择设置，点击「查看待应用的修改」，逐项核对原值和目标值。可以单独移除、返回编辑或全部取消。只有点击「应用修改」后才会写入当前账户。待应用的选择仅在本次会话中保留。减少打扰与资源管理器增强页面也提供分组核对，单独确认的操作除外。

| 分组 | 支持的选项 |
| --- | --- |
| 桌面 | 此电脑、回收站、用户的文件、网络、控制面板。隐藏图标不会删除文件 |
| 任务栏 | 左侧或居中对齐、搜索显示方式、小组件、任务视图 |
| 外观 | 系统和应用分别切换深浅模式、透明效果、窗口最小化和最大化动画 |
| 鼠标 | 提高指针精确度（鼠标加速）。保留两个加速阈值，不修改指针速度 |

- 暂不支持 Windows Server 和旧版 Windows 的任务栏选项。搜索的四种显示方式需要 Windows 11 版本 22621.1344 或更高。部分变更需要刷新桌面，或在注销并重新登录后才能看到。Sill 不会为此自动重启资源管理器。
- 已识别的策略限制、未知设置值或备份冲突会阻止写入。系统也可能拒绝普通账户写入个别项目，例如某些版本的小组件开关。应用前会核对整组选择。写入途中如有失败，Sill 会停止，列出逐项结果，保留已完成项目的备份。
- 通过「我的修改」还原首次修改前的状态。反复修改同一项不会覆盖原值，包括原来不存在的注册表值和鼠标的加速级别。

## 资源管理器增强

- **导航窗格**可展开到当前位置、显示所有文件夹或库、隐藏空驱动器。移动盘去重是独立的全机操作，需要管理员同意。Sill 将注册项原样改名并保留还原标记，仍可从「此电脑」访问磁盘。若系统拒绝写入或发现冲突，会停止操作。
- **文件夹视图**可选择详细信息、列表、平铺、内容或图标，也可以显示完整路径、紧凑间距、状态栏，或关闭缩略图。只修改普通文件夹的默认模板和下载模板的分组标记，不会清除 Windows 已经记住的布局。具体效果取决于 Windows 版本和文件夹类型。
- **取消当前下载分组**需要在文件资源管理器中只打开一个「下载」标签页，再回到 Sill 的「文件夹视图」。单独确认后，会保存分组列和方向并取消分组。还原时也要先打开该文件夹。分组已在别处改变时不会覆盖。
- **右键菜单**控制「发送到」「授予访问权限」「共享」「还原以前的版本」四个经典扩展的可见性。不会删除处理程序或更改共享权限。其他应用已经屏蔽的条目不可修改。部分选项需要重新打开资源管理器或重新登录。

    sill-cli explorer
    sill-cli explorer default-view details
    sill-cli explorer full-path on
    sill-cli explorer downloads-grouping off --confirm
    sill-cli restore downloads-grouping

## 减少打扰

在「推荐」「搜索」「系统提示」中逐项选择，也可以预览清爽预设。预设会把当前可用、未关闭的推荐和系统提示列入待确认清单，保留手动选择，跳过受管理的项目和旧版 Copilot 按钮。未设置的选项显示为「跟随系统」。不会卸载应用、关闭安全通知或禁用本地搜索。部分设置需重新登录才生效。商店建议和 Copilot 控件只在检测到相关选项时开放。

网页建议单独确认，需管理员权限。它只在当前桌面账户没有已有策略时设置 DisableSearchBoxSuggestions，也会影响资源管理器的最近搜索记录显示。Windows 版本和地区可能影响实际效果。该项不进入清爽预设或导出方案。

    sill-cli quiet
    sill-cli quiet preset
    sill-cli quiet preset --confirm
    sill-cli quiet highlights off
    sill-cli quiet web-suggestions off --confirm

## 声音管理

接入耳机或扬声器后点击刷新，切换 Windows 的常规与媒体输出。设备切换使用系统提供的 IPolicyConfig 接口，部分 Windows 版本可能不可用，此时可打开系统声音设置。不会主动修改默认通信设备。

主音量和当前媒体设备上的应用会话可以直接调整。Sill 保留首次修改前的值，建议在退出应用或断开设备前还原。新会话、外部修改和无法识别的设备不会沿用旧会话的还原操作。

## 窗口布局

在布局中保存当前可见、正常显示且有响应的窗口。显示器可用区域变化时，会按比例调整目标位置。重新打开的程序只在程序路径和窗口类能唯一匹配时还原。无法匹配、显示器缺失、最大化和最小化的窗口会跳过。不会保存文档标题，也不会启动或关闭程序。

拔掉副屏后找不到应用时，按 Ctrl+K 搜索「找回窗口」。勾选完全离屏的普通窗口，选一个目标屏幕，预览并确认。单屏也可使用。保留窗口尺寸，部分可见或横跨两屏的窗口不自动移动。多屏时还可单独移动一个窗口。撤销可能把窗口送回屏幕外，界面会再次确认，命令行需在 --confirm 前加 --allow-offscreen。

    sill-cli layouts rescue
    sill-cli layouts rescue 1 --confirm
    sill-cli layouts move 1 2 --confirm

套用或集中窗口前可查看即将移动的应用。程序可能限制自身尺寸或拒绝移动。撤销只处理位置仍与上次移动结果一致、原显示区域仍可用的原窗口。重新排列前请刷新列表。

    sill-cli layouts
    sill-cli layouts save 1 --confirm
    sill-cli layouts recall 1
    sill-cli layouts recall 1 --confirm
    sill-cli layouts gather 1 --confirm
    sill-cli layouts undo --confirm

## 布局库

在「布局库」中直接拖动窗口示意图。可点选窗口编号将其置于图的最前面，或点显示器按钮跨屏预览。确认后才移动，回到「窗口布局」可撤销。旧槽位继续可用，在布局库中选取后可另存为新布局。最多 32 份，名称最长 40 字符，受本地记录大小限制。在名称栏输入新名称后可复制或重命名。

新布局保存显示器接口摘要，编号变化时按摘要找回屏幕。Windows 无法提供摘要和旧槽位的场合只能按编号预览，请确认目标。同一应用重开多个窗口时可按当前屏幕和坐标配对，每个窗口只能用一次。失联的屏幕可手动改选。未匹配的行不会被移动或另存。设备联动开启后会对持续两次检测到的屏幕变化发出提示。

## 场景模式

先按需调整窗口、播放设备、主音量和明暗模式。进入「场景模式」或刷新，选择要保存的部分，给场景起名，例如「办公」「游戏」或「影音」。最多保存 12 个场景，每个名称不超过 40 个字符。确认前会显示实际采集到的项目。音量与播放设备绑定，系统未指定主题时不捕获该主题。

预览后再切换。目标设备断开时会跳过声音设置，也可只调整窗口。不会改变默认通信设备或显示器分辨率。撤销按最近切换倒序进行，保留手动改过的项目。部分失败可重试撤销，无法再匹配的记录可单独放弃，放弃记录不会移动窗口或改变设置。本机场景独立于可导出的设置方案。

    sill-cli scenes save Office --confirm
    sill-cli scenes use Office
    sill-cli scenes use Office --layout-only --confirm
    sill-cli scenes undo --confirm

## 设备联动

将显示器、播放设备或两者的当前组合关联到一个本机场景。建议先用「办公」和「影音」试用。每个场景最多关联一条规则，切换设备后可以重新绑定。删除或更改原场景后，原规则将失效。匹配依据是设备标识的摘要，不依赖列表顺序或设备名称，换接口或重新安装驱动可能需要重新绑定。规则不随方案导出。

联动默认关闭。开启后仅在 Sill 运行时每隔约 8 秒检查一次。连续两次匹配才提示，组合条件优先。遇到冲突或设备信息不足时不猜测。忽略提醒后，匹配结果稳定改变前不会重复打扰。点击提醒只打开场景预览，仍需手动确认才能应用。启用托盘后还会尝试发送系统通知。

命令行显示一次即时匹配结果，不会启动监视或应用场景。命令行切换开关后，在已打开的 Sill 中刷新「设备联动」或重新打开程序。

    sill-cli automation
    sill-cli automation bind Office both --confirm
    sill-cli automation on --confirm
    sill-cli automation off --confirm
    sill-cli automation remove Office --confirm

## 文件工具

将文件或文件夹拖到「文件工具」，或直接粘贴路径按回车。支持资源管理器复制的带引号路径。文件夹会递归查询子文件，最多遍历 2,048 个条目、检查 512 个文件，按 PID 去重并报告跳过项。遇到重解析点、无权限或长路径会跳过。不能检测所有目录句柄，也不能据此判断是否可安全移除设备。

用 Windows 重新启动管理器查询文件占用，显示程序和 PID。未报告占用不能保证文件可删除。不会强制解锁或关闭程序。路径长度按 UTF-16 单元计算，可复制常规路径或长路径格式。超过 259 个单元时会跳过占用查询。旧软件和文件选择器可能不接受长路径，可用命令行直接传入。

校验和比较使用本机流式读取，可能触发云盘下载。比较会先检查文件大小，再核对 SHA-256。文件不同或读取失败时，命令行返回 1 并说明原因。

    sill-cli file info "C:\Data\example.zip"
    sill-cli file hash "C:\Data\example.zip"
    sill-cli file compare "C:\Data\example.zip" "D:\Backup\example.zip"

## 启动项管理

检查个人及公共启动文件夹，以及当前账户和全机的 Run 项（含全机 32 位项）。可筛选启用、禁用、文件缺失和本工具修改过的条目。公司名称和描述来自程序版本信息，不能证明发行者身份。不会执行程序或显示命令行参数。仅在能确认本机固定盘上的目标不存在时标记缺失。

- 只可修改当前账户已识别的 StartupApproved 启用状态。确认后下次登录生效。原始状态含不存在的值和禁用时间戳。命令、快捷方式或启动状态改变后会阻止旧备份覆盖新项目。
- 在本页的「我的修改」筛选中还原启动项。它们与本机应用绑定，不随方案导出，也不包含在全局批量还原中。删除程序前请先还原。
- OneDrive、Edge 等程序注册普通启动项时，会随清单显示。Edge 启动增强、服务、计划任务、商店启动任务等由各应用或 Windows 管理。Sill 不会结束进程或改动启动命令。

    sill-cli startup list
    sill-cli startup disable ID --confirm
    sill-cli startup restore ID --confirm

## 我的方案

新建方案时勾选要保存的当前设置，给它起个不同的名字，例如「办公室」或「家用」。未指定的系统默认值、受管理的设置和权限敏感的操作不能保存。导入只会把方案存到本机。选中方案后先看差异，再勾选要改的项目并确认。还原操作在「我的修改」中完成。

方案保存在 %LOCALAPPDATA%\Sill\Profiles，导出的 JSON 仅包含格式版本、名称和已知选项。文件上限为 64 KiB，禁止重复项目、未知字段和自定义指令。导出或导入同名文件时不会覆盖已有内容。删除方案不修改系统。

    sill-cli profiles save Office extensions task-view
    sill-cli profiles export Office office.json
    sill-cli profiles import office.json
    sill-cli profiles show Office
    sill-cli profiles apply Office extensions --confirm

## 生效与还原

- 资源管理器的四个选项仅修改当前账户。已打开的文件夹可能需要刷新，启动位置在打开新窗口时生效。遇到不认识的值（如其他启动位置）会保留原值。
- 右键菜单需要重启资源管理器。Sill 会记住当前桌面的待重启状态。重启会中断文件操作，请等复制、移动或删除结束。确认后 Sill 会尝试在独立窗口中重新打开原有文件夹。
- 备份保存在注册表的 Software\Sill\Backup 下。当前用户的备份在 HKCU，需要管理员权限写回的备份在 HKLM。还原后清理相应备份。原来没有值的选项会恢复到没有值的状态。
- 「我的修改」只展示 Sill 有备份的设置。旧版本未留下备份的改动无法追溯。有备份读取失败时会单独报告，其他项目仍可还原。发生冲突时保留备份，批量还原会跳过这些项目。取消授权或出现错误会停止后续操作，已完成的还原保留。还原后可以逐项查看结果。

## 命令行

在解压目录的 PowerShell 中运行以下命令。前三条仅读取状态，其余命令是可单独使用的示例。

```powershell
.\sill-cli.exe status
.\sill-cli.exe changes
.\sill-cli.exe personalize
.\sill-cli.exe personalize desktop-pc on
.\sill-cli.exe personalize alignment left
.\sill-cli.exe personalize search icon
.\sill-cli.exe personalize apps-theme dark
.\sill-cli.exe personalize acceleration off
.\sill-cli.exe restore desktop-pc
.\sill-cli.exe folders extensions on
.\sill-cli.exe folders hidden on
.\sill-cli.exe folders this-pc on
.\sill-cli.exe folders recent off
.\sill-cli.exe restore extensions
.\sill-cli.exe restore all --confirm
```

`personalize` 列出设置 ID、当前值、可选值和限制。加上 ID 和可选值后会立即应用单项设置。

`folders` 支持 `on`、`off` 和 `restore`。单项还原使用 `changes` 所列的 ID。完整选项见 `sill-cli.exe --help`。退出码 0 表示操作完成，1 表示失败，2 表示参数错误，3 表示取消管理员授权。

## 开发

需要 Rust 1.100 以上、MSVC 和 Windows SDK。在 PowerShell 或 CMD 中运行以下命令。Git Bash 自带的 /usr/bin/link 可能会遮蔽 MSVC 的 link.exe。

```powershell
cargo run -p sill
cargo run -p sill -- --page=personalization --group=taskbar
cargo run -p sill -- --lang=en --dark --page=folders
cargo run -p sill -- --lang=zh-CN --light --page=changes
cargo run -p sill-cli -- status
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --profile dist --locked
```

核心库在 [crates/core](crates/core)，每个工具独立检测、应用、还原，不依赖界面。[桌面程序](crates/app) 与 [命令行](crates/cli) 共用核心库。测试使用模拟工具和 HKCU\Software\SillTest 下的临时键。CI 在 Windows Server 上构建 x64 便携包，在 Windows 11 ARM64 上运行核心库测试，并通过系统的 x64 兼容支持检查同一个便携包。发布构建在 target/dist 目录。

## Windows 11 还原检查

便携包附带 `check-windows11.ps1`。它校验两个程序，独立读取任务栏注册表值并与命令行的四项结果交叉核对。仅使用只读查询，不修改系统设置、不请求提权、不上传数据。以下步骤适用于允许执行该脚本的 Windows 11 测试账户。

1. 在解压目录打开普通权限的 PowerShell，运行 `.\check-windows11.ps1 -Save .\before.json`。它新建一份本地记录，不覆盖已有文件。
2. 在 Sill 中选择不同分组的设置，先取消一次，再执行 `.\check-windows11.ps1 -Compare .\before.json`。确认一致后，应用一组修改，观察实际效果。用「我的修改」只还原这次改动的条目。
3. 保存工作，注销并重新登录同一测试账户。在同一目录用相同权限再次运行 `.\check-windows11.ps1 -Compare .\before.json`。有差异时会列出项目名，脚本不会尝试修复。也可在还原前后分别保存不同的记录来检查注销后的变化。

记录包括 Windows 版本、是否具备管理员权限、14 项个性化设置及其存储值、鼠标阈值和速度、Sill 修改列表。请将文件保留在本地。比对相同仅说明这些记录一致，仍需观察实际桌面、任务栏和权限弹窗。

### 设备和窗口还原检查

要比较还原前后的工作区、离屏窗口数量、多媒体默认设备和主音量，可在同一目录运行以下命令。选填应用名可以同时记录该程序的普通窗口坐标。请保持该程序打开，并使用相同的显示器组合和应用筛选条件。

    .\check-hardware.ps1 -Application notepad.exe -Save .\desk.json
    .\check-hardware.ps1 -Application notepad.exe -Compare .\desk.json

只在本地保存摘要、坐标、计数和整数音量百分比。未检测到设备时会提示声音检查不完整。记录一致后，仍需确认实际声音、默认角色、缩放和显示效果。检查脚本不会修改系统设置或上传记录。

## 发布检查

1. 在 Windows 11 测试账户上分别用普通权限和管理员权限启动。确认查询状态不会写入备份，修改后重开程序仍能还原，包括原先未设置的值。
2. 在普通账户中取消一次管理员授权，核对已完成、已取消和未执行的项目。再用另一个管理员授权，确认只修改目标账户的设置。
3. 通过 Windows 设置改动有备份的项目，核对冲突提示。在有组策略的环境中确认受管项不可修改。
4. 用测试文件检查复制期间的重启提示，等复制结束后再确认重启，核对文件夹窗口和待重启状态。
5. 在 Windows 11 测试账户中记录桌面、任务栏、系统及应用模式和鼠标初始状态。先取消一次待应用列表，再跨组应用并逐项还原，核对注销后状态。
6. 在有耳机、扬声器和两个不同 DPI 显示器的电脑上测试切换与撤销。手动调音量、移动窗口、拔掉副屏，检查旧备份不会覆盖后续操作。核对音量还原及两个默认角色，并试用至少一个有窗口尺寸限制的应用。
7. 检查自动更新默认关闭。在网络受限的机器上手动检查，核对本地设置功能可继续使用。准备发布时检查 ZIP 的文件名和摘要。
8. 同时打开一个离屏窗口、一个部分可见窗口和一个普通窗口。确认只有第一个需要找回，再检查逐项排除、撤销提醒、关闭重开和手动移动。用不同比例和主屏顺序复测。
9. 测试场景遇到缺失设备时的仅布局切换、外部修改和撤销。核对托盘退出、快捷键冲突后原组合仍可用。用扩展坞重连和睡眠唤醒检查联动，重复连接不应自动应用场景。检查带引号的路径、拖放和实际占用的子文件。
10. 推送与工作区版本匹配的版本标签，例如 `v1.5.0`。Windows 检查通过后，工作流生成附带 ZIP 和 SHA-256 的 Release 草稿。审核下载和说明后再发布。

## 许可证

[GPL-3.0-only](LICENSE)。Copyright (C) 2026 EggFine。
