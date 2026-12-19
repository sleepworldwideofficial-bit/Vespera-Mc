# Vespera · 暮星 (`v1.0.0`)

纯 Rust 编写的跨平台轻量级 Minecraft 启动器（`eframe/egui 0.29` + `tokio` + `reqwest` + `flate2`）。

> **支持平台**：Windows 10/11 (`x86_64`) & macOS (`x86_64`)
>
> **意见反馈邮箱**：`sleepworldwide.official@gmail.com`

---

## 核心特性

### 1. Windows 与 Intel / AMD 硬件专项优化
- **自动硬件识别**：启动时探测 CPU 厂商与微架构（Intel 12~14 代/Core Ultra 大小核、AMD Ryzen X3D / 多 CCD）、GPU 厂商（NVIDIA / AMD Radeon / Intel Arc & 核显）与物理内存。
- **Intel 专属优化**：注入 `-XX:+UseAES -XX:+UseAESIntrinsics -XX:+UseFMA -XX:+UseVectorCmov`，并针对大小核将 GC 并行线程约束在 P-Core 规模内，防止后台 GC 抢占能效核导致帧时间毛刺。
- **AMD 专属优化**：针对 Ryzen 多 CCD / X3D 启用 `-XX:+UseNUMA -XX:+UseSHA` 并将 GC 线程限制在单 CCD 物理核数内；在 Windows + AMD Radeon 下附加 OpenGL 多线程防卡顿优化环境变量。
- **Windows 系统级优化**：`javaw.exe` 无黑框启动、游戏进程调度优先级提升（High）、一键切换高性能/平衡电源计划（`powercfg`）及禁用 Java2D DDraw/D3D 冲突。

### 2. 多模式账号登录
- **微软官方正版登录**：标准桌面 OAuth 授权流与自定义 Azure Client ID 设备码流，启动前自动 `refresh_token` 续期。
- **第三方外置登录（Yggdrasil / authlib-injector）**：内置 LittleSkin、MUA 皮肤站快捷填入，支持 ALI 自动发现、多角色选择、令牌刷新（不保存明文密码）；启动时自动从 BMCLAPI 缓存 `authlib-injector.jar`。
- **离线账号**：标准 UUID v3、支持本地 PNG 皮肤导入与单机资源包注入。

### 3. 下载全面加速
- **自动测速择优（`Auto` 默认开启）**：自动测速 BMCLAPI vs Mojang、MCIM vs Modrinth，失败自动回退。
- **大文件 6 分片 Range 多线程并发下载**、Tokio 阻塞池 32、HTTP 连接池 64 + `tcp_nodelay`、128KB `BufWriter`、异步 SHA-1 校验（`assets/objects/` 大小一致快速跳过）。

### 4. 内容下载、AI 整合包、投影与重复检测
- **内容下载中心**：Mod、光影包、材质/资源包（25 项分类）、整合包、世界地图与投影原理图（MineMev）。
- **DeepSeek AI 整合包工坊**：需求 → MC → 并发去重安装 Mod → 预设配置与真实 `config/` 深度平衡调参。
- **Mod 重复性检测**：下载前 + 落盘前 JAR 元数据双重查重（拦截同 `mod_id` 与互斥渲染引擎）。
- **投影与世界管理**：纯 Rust `flate2` 跨平台解析 `.litematic` / `.schem` / `.nbt` 与 `level.dat`；支持一键安装 Litematica/Forgematica + MaLiLib。

### 5. 双语与诗意简介
- **中英双语实时切换**：仅位于 **外观与设置** 顶部，全界面覆盖。
- **每次启动随机文艺简介**：16 句中英对照暮星主题诗意短句，启动自动轮换不重复。

---

## Windows 构建方法

在安装有 Rust（`msvc` 工具链）的 Windows 10/11 电脑中解压源码包，在项目根目录运行：

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\build-windows.ps1
```

或在 GitHub 仓库启用 `.github/workflows/release-windows.yml` 手动触发 `Build Windows Release` 自动生成 `Vespera-Windows-x86_64-v1.0.0.zip`。

---

## 免责声明 / Disclaimer

1. Vespera（暮星）是独立的第三方 Minecraft 启动器，与 Mojang AB、Microsoft 及其关联公司无隶属、授权或赞助关系。
2. 所有登录令牌与 API Key 仅保存在本机配置目录，绝不上传或保存明文密码。请支持正版游戏。
3. 模组、光影、资源包、整合包、世界、投影及 DeepSeek AI 生成方案来自第三方社区或用户自备 API，使用前请备份重要存档。
4. 意见与问题反馈邮箱：`sleepworldwide.official@gmail.com`。
