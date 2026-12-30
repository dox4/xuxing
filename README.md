# 徐行 (xuxing)

> 莫听穿林打叶声，何妨吟啸且徐行。
>
> —— 苏轼《定风波》

**徐行** 是一个 macOS 键盘防抖守护进程。它通过 Core Graphics Event Tap 在系统层面拦截键盘事件，识别并丢弃按键抖动（bouncing），让每次击键都干净利落。

## 防抖逻辑

对每个按键独立追踪：当检测到 **KeyDown → KeyUp → KeyDown** 的快速序列，且间隔小于配置的延迟阈值时，判定为抖动并丢弃该事件。每个按键可独立配置延迟，也支持按键盘设备类型跳过特定设备。

## 系统要求

- macOS 10.15 或更高版本
- 需要授予 **辅助功能权限**（系统设置 → 隐私与安全性 → 辅助功能）

## 安装

```bash
git clone https://github.com/dox4/xuxing.git
cd xuxing
make
```

## 配置

配置文件位于 `~/.xuxing/config.toml`，首次运行时会自动生成默认配置。

### 配置示例

```toml
[delays]
# 所有键的默认防抖延迟（毫秒）
ALL = 40
# 特定键的延迟会覆盖默认值
A = 80
Space = 60
Return = 50

[options]
# 是否启用防抖过滤（false 时只监听不拦截）
enabled = true
# 丢弃抖动事件时也更新时间戳，使链式拦截更激进
use_dropped_timestamp = false
# 跳过指定 keyboard_type 的设备
skip_keyboard_types = []
```

### 按键名称参考

| 类别 | 可用名称 |
|------|---------|
| 字母 | `A` `B` `C` ... `Z` |
| 数字 | `0` `1` `2` ... `9` |
| 符号 | `-` `=` `[` `]` `\` `;` `'` `,` `.` `/` `` ` `` |
| 功能键 | `Space` `Return` `Tab` `Escape` `Delete` `Home` `End` `PageUp` `PageDown` |
| 方向键 | `LeftArrow` `RightArrow` `DownArrow` `UpArrow` |
| 修饰键 | `Shift` `RightShift` `Control` `RightControl` `Option` `RightOption` `Command` `RightCommand` `CapsLock` `Fn` |
| 小键盘 | `Keypad0`-`Keypad9` `KeypadPlus` `KeypadMinus` `KeypadMultiply` `KeypadDivide` `KeypadEnter` `KeypadPeriod` |
| F 键 | `F1` `F2` ... `F12` |

## 使用

### 手动运行

```bash
# 前台运行（Ctrl+C 停止）
xuxing

# 或从源码运行（使用独立构建目录，不替换 LaunchAgent 的程序）
CARGO_TARGET_DIR=target/run cargo run
```

### 作为 LaunchAgent 开机自启

```bash
# 生成并安装 plist
make install

# 加载服务
launchctl load ~/Library/LaunchAgents/com.github.dox4.xuxing.plist

# 卸载服务
launchctl unload ~/Library/LaunchAgents/com.github.dox4.xuxing.plist
make uninstall
```

### 查看日志

```bash
tail -f ~/.xuxing/xuxing.log
```

### 本地固定签名

`make` 使用登录钥匙串中的 `xuxing Development` 自签证书，将 Release 程序签名标识固定为 `com.github.dox4.xuxing`。macOS 通过证书与标识关联辅助功能权限；重新构建必须走 `make` 或 `make release`，不能回退到 ad-hoc 签名。证书仅用于当前用户的代码签名信任；私钥保存在登录钥匙串。删除证书或更改标识会要求重新授权。

`CARGO_TARGET_DIR=target/run cargo run` 不会替换运行服务的 Release 文件，但需为该临时程序单独授予辅助功能权限，或使用 `make` 提供的签名产物。

### Makefile 命令

| 命令 | 说明 |
|------|------|
| `make` | Release 构建 + 生成 plist（默认目标） |
| `make release` | Release 构建 |
| `make plist` | 生成 LaunchAgent plist 文件 |
| `make install` | 构建并签名 release + 生成 plist + 安装到 `~/Library/LaunchAgents/` |
| `make restart` | 重启已注册的 LaunchAgent |
| `make uninstall` | 卸载 plist |
| `make check` | 运行 cargo check |
| `make lint` | 运行 cargo clippy |
| `make fmt` | 格式化代码 |
| `make clean` | 清理构建产物 |

## 技术栈

- **语言**: Rust (edition 2024)
- **核心依赖**: Core Graphics (Event Tap)、Core Foundation (CFRunLoop)
- **配置**: TOML，位于 `~/.xuxing/config.toml`
- **日志**: tracing + tracing-appender，非阻塞写盘，按天轮转

## 项目结构

```
src/
├── main.rs      # 入口：Event Tap 设置、信号处理、CFRunLoop
├── config.rs    # TOML 配置加载/保存、键名映射
├── filter.rs    # 防抖检测核心逻辑（每键状态机）
└── logger.rs    # tracing 日志初始化
```

## 灵感来源

徐行的防抖算法和 Event Tap 架构参考了以下两个优秀的 macOS 键盘防抖项目：

- [DebounceMac](https://github.com/nobu-g/DebounceMac) — 基于 Swift 的键盘去抖工具
- [Unshaky](https://github.com/aahung/Unshaky) — 功能丰富的 macOS 按键防抖应用

徐行是这两个项目的 Rust 重写版，保留了核心防抖逻辑，同时简化了配置和使用方式。

## 许可

本项目采用 [MITNC-1.0](LICENSE)（MIT + NO CLAUDE License），SPDX 标识为 `LicenseRef-MITNC-1.0`。非 Excluded Party 主体享有使用、修改、分发及商用的 MIT 式权限；Anthropic 及许可证第 2 条定义的 Excluded Party 不获得该许可。完整条款以 [LICENSE](LICENSE) 为准。

本许可证为源码可见许可证，不属于 OSI 批准的开源许可证或 FSF 自由软件许可证。

## 第三方声明

`src/filter.rs` 的键盘抖动过滤逻辑源自 [Unshaky](https://github.com/aahung/Unshaky) 的 `ShakyPressPreventer.m`。Unshaky 的 MIT 许可证及版权声明保存在 [LICENSE-Unshaky](LICENSE-Unshaky)。
