# ThemeSwitcher2

按**日出日落**自动切换 Windows 深色/浅色模式与鼠标指针方案的托盘工具。Rust 重写版,原 C# 版见 [ThemeSwitcher](https://github.com/Bais233/ThemeSwitcher)。

| 浅色 | 深色 |
|---|---|
| ![浅色模式界面](assets/ui-light.png) | ![深色模式界面](assets/ui-dark.png) |

- 托盘常驻,日出切浅色、日落切深色(各支持 ±720 分钟偏移)
- **启动补课**:错过事件才开机也会立刻对齐到当前时刻应有的模式
- **本地 NOAA 天文计算**,核心切换零网络依赖(联网仅用于定位)
- 深浅色各挂一个**鼠标指针方案**:支持注册表方案 + `C:\Windows\Cursors` 下未注册的社区指针包(自动识别角色)
- 指针包只写识别到的角色,未识别的保持现状,**绝不静默覆盖你的指针**
- 在设置界面切换 **IP 自动定位** 和 **自选定位**，可搜索城市或离线输入经纬度。
- 单 exe 双模式(引擎/`--ui` 界面),无运行时依赖;设置存 `%APPDATA%\ThemeSwitcher2\settings.ini`

## 使用

从 [Releases](https://github.com/Bais233/ThemeSwitcher2/releases) 下载(或 Actions artifact),单文件:

- `ThemeSwitcher2.exe` — 直接运行即托盘常驻;托盘菜单"设置界面…"打开图形设置(同一 exe 以 `--ui` 参数启动独立界面进程)

托盘右键菜单:

- 当前状态(灰字,实时刷新)
- 切换到浅色模式 / 切换到深色模式
- 开机自启(勾选)
- 设置界面…(打开图形设置)
- 打开配置文件 / 重读配置
- 退出

## 选择定位

右键托盘图标，打开「设置界面…」，在「定位」里选择使用哪种位置。

- **IP 自动定位** 是默认选项。切回此项会重新按网络出口定位。
- **自选定位** 支持输入城市名，例如 `哈尔滨`。点「查找」或按回车，核对候选地点的省市后点「选用」。地名查询使用 [OpenStreetMap Nominatim](https://www.openstreetmap.org/copyright)，只有提交查询时才会发送地名。
- **离线输入** 可直接填 `纬度,经度`，例如 `39.90，116.40`，再点「应用」或按回车。中英文逗号均可。纬度为 −90 到 90，经度为 −180 到 180，南纬和西经用负数。

选用地点或应用坐标后，程序会自动保存并重新计算切换时间，无需重启。选中的地点使用本地保存的坐标，离线重启也能使用。搜索失败或坐标无效时保持原位置。日出、日落和下次切换时间均按电脑所在时区显示。

## 配置(settings.ini)

| 键 | 默认 | 说明 |
|---|---|---|
| `SwitchApps` | `true` | 切换应用主题(`AppsUseLightTheme`) |
| `SwitchSystem` | `true` | 切换系统主题(任务栏/开始菜单) |
| `SunriseOffsetMin` | `0` | 日出偏移(正 = 推迟切浅色) |
| `SunsetOffsetMin` | `0` | 日落偏移(正 = 推迟切深色) |
| `SwitchCursor` | `false` | 切主题时同步切换指针方案 |
| `CursorLightScheme` | `(不修改)` | 浅色指针;`(不修改)` = 不碰指针 |
| `CursorDarkScheme` | `(不修改)` | 深色指针 |
| `Location` | 空 | `纬度,经度` / 地名 / 空 = IP 自动定位 |
| `LocationName` | 空 | 搜索选中的地点名称，仅供显示。手动编辑坐标时可清空此项 |
| `Autostart` | `false` | 开机自启(HKCU Run) |

保存配置文件后程序会自动重读。也可在托盘菜单中选择「重读配置」。

## 云端编译

推送到 `master` 或 `main` 时，GitHub Actions 会在 `windows-latest` 上编译发布版。也可手动触发构建，在 Actions 中下载产物。推送 `v*` 标签会自动发布 Release，附件仅含 `ThemeSwitcher2.exe`。

## License

MIT
