# Bandori Pet

> 把心爱的邦邦角色放在手机桌面上，随时戳一戳 ✨

<p align="center">
  <a href="https://github.com/HELPMEEADICE/BANDORI-PET-Android"><img alt="GitHub Repo" src="https://img.shields.io/badge/GitHub-BANDORI--PET--REV-ff69b4?logo=github"></a>
  <a href="https://github.com/HELPMEEADICE/BANDORI-PET-Android/blob/main/LICENSE"><img alt="License" src="https://img.shields.io/github/license/HELPMEEADICE/BANDORI-PET-Android?color=blue"></a>
  <a href="https://github.com/HELPMEEADICE/BANDORI-PET-Android/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/HELPMEEADICE/BANDORI-PET-Android?color=yellow"></a>
  <a href="https://github.com/HELPMEEADICE/BANDORI-PET-Android/network/members"><img alt="Forks" src="https://img.shields.io/github/forks/HELPMEEADICE/BANDORI-PET-Android?color=orange"></a>
  <a href="https://kotlinlang.org/"><img alt="Kotlin" src="https://img.shields.io/badge/Kotlin-2.4.21-7F52FF?logo=kotlin&logoColor=white"></a>
  <a href="https://www.rust-lang.org/"><img alt="Rust" src="https://img.shields.io/badge/Rust-1.88+-000000?logo=rust&logoColor=white"></a>
  <a href="https://github.com/HELPMEEADICE/Neocari"><img alt="Live2D Runtime" src="https://img.shields.io/badge/Live2D-Neocari-EE82EE?logo=rust&logoColor=white"></a>
  <a href="https://github.com/HELPMEEADICE/BANDORI-PET-Android"><img alt="Last Commit" src="https://img.shields.io/github/last-commit/HELPMEEADICE/BANDORI-PET-Android?color=green"></a>
</p>

Bandori Pet 是一个 Android 桌面宠物 / 动态壁纸应用，使用 Live2D 模型驱动 BanG Dream! 系列角色的动态演出。基于 Compose 和 Rust / Neocari，支持 MOC2 和 MOC3 格式模型。渲染默认使用 Vulkan，设备没有兼容的 Vulkan 支持时使用 OpenGL ES 2.0。

---

## 功能速览

- 📱 **桌面宠物模式** —— 角色在你的屏幕上自由活动，戳她会触发动作反馈
- 🖼️ **动态壁纸模式** —— 把角色设为系统动态壁纸，解锁屏幕就能看到她们
- 🎭 **多角色多服装** —— 覆盖 10 个乐队、45+ 角色，每人多套服装随意切换
- ⚙️ **帧率可调** —— 15~120 FPS，开启垂直同步，性能与流畅度自己拿捏
- 🎨 **Material 3 设计** —— 粉紫色调主题，浅色 / 深色自动适配

---

## 前置条件

| 工具 | 版本 / 说明 |
|------|------------|
| Android Studio | 支持 AGP 9.5 的最新版 |
| Android SDK | compileSdk 36, targetSdk 35, minSdk 26；Build Tools 37.0.0 |
| Android NDK | 30.0.16248370（用于编译 Rust JNI 库） |
| Rust | 1.88+ stable，需安装 `aarch64-linux-android` target |
| cargo-ndk | 当前稳定版，由 Gradle 调用 |
| JDK | 27（CI 使用；最低 17） |
| Gradle | 由项目 wrapper 管理，无需单独安装 |

> **注意**：本项目默认只构建 `arm64-v8a` 架构。模拟器请使用 arm64 镜像，真机没问题。

---

## 项目结构

```
Bandori-Pet-Android/
├── app/                          # Android 应用模块
│   ├── build.gradle.kts          # 应用构建配置
│   └── src/main/
│       ├── AndroidManifest.xml
│       ├── rust/                 # Rust JNI：Neocari、Vulkan 与 GLES 渲染循环
│       │   ├── Cargo.toml
│       │   └── src/
│       ├── java/com/bandori/pet/ # Kotlin 源码
│       └── res/                  # 资源文件
├── band.json                     # 乐队 & 角色定义
├── outfit.json                   # 角色服装映射
├── band_logo/                    # 乐队 Logo 图片
├── icon.png                      # 应用图标
├── docs/                         # 补充文档
├── models/                       # [需自行提供] 角色模型文件
└── jniLibs/                      # [需自行提供] 预编译 .so 文件
```

`models/`、`jniLibs/` 均被 `.gitignore` 排除，需要自行准备。

---

## 获取 & 编译原生库

Neocari 是跟随上游默认分支的纯 Rust 依赖，随 `libbandoripet.so` 由 Gradle / Cargo 构建并打包。只需额外准备 Zstd 的 Android 原生库。

### 0. 安装 Rust Android 工具链

```bash
rustup target add aarch64-linux-android
cargo install cargo-ndk
```

`cargo-ndk` 会自动查找 Android Studio 安装的 NDK。项目固定输出 `arm64-v8a`，并以 Android API 26 作为最低原生平台版本。

### 1. 获取 libzstd-jni.so

Kotlin 层的 Zstd 解压依赖 `com.github.luben:zstd-jni`，但其 JAR 不含 Android 原生库，需手动从 AAR 提取。

```bash
# 下载 AAR
curl -sL "https://repo1.maven.org/maven2/com/github/luben/zstd-jni/1.5.6-9/zstd-jni-1.5.6-9.aar" \
  -o zstd-jni-1.5.6-9.aar

# 解压获取 .so
unzip -o zstd-jni-1.5.6-9.aar -d zstd-aar-extract
cp zstd-aar-extract/jni/arm64-v8a/libzstd-jni-1.5.6-9.so \
  <项目根目录>/app/src/main/jniLibs/arm64-v8a/

# 清理
rm -rf zstd-jni-1.5.6-9.aar zstd-aar-extract
```

### 2. libbandoripet.so（项目 JNI 库）

这个由 Cargo 在 Gradle 构建时自动编译，**无需手动复制**。只要 Rust Android target、`cargo-ndk` 和 NDK 已安装即可。

Debug/Release 构建分别输出到 `app/build/generated/rustJniLibs/`，Cargo 中间产物保存在 `app/build/rust-target/`，两者都会随 `gradlew clean` 清理。

### 最终 jniLibs 目录长这样

```
app/src/main/jniLibs/arm64-v8a/
├── libzstd-jni-1.5.6-9.so        # Zstd 解压
└── (libbandoripet.so 由 Cargo/Gradle 自动生成，不放在此目录)
```

---

## 获取 Live2D 运行时 & 模型

### Neocari 运行时

使用 [HELPMEEADICE/Neocari](https://github.com/HELPMEEADICE/Neocari) 默认分支的最新提交。
每次 Gradle 原生构建和相关 CI 检查前都会更新 Neocari 的 `Cargo.lock` 记录，随后使用 `--locked` 构建；其他依赖仍由锁文件固定。直接运行 Cargo 时，先执行 `cargo update --manifest-path app/src/main/rust/Cargo.toml --package neocari`。
无需提供 Lua 脚本、LuaJIT 动态库或官方 Cubism Core。

Rust 适配层直接读取 `.zst` 的 `archive://` 内存资源，支持 MOC2 / MOC3 的动作、
表情、物理、Pose、眨眼、呼吸、视线和口型。Vulkan 和 OpenGL ES 后端绘制 Neocari 网格，
支持普通、叠加、乘算、滤色混合及柔和 / 反向裁剪遮罩；模型切换后释放旧模型和 GPU 资源。
实现与验证范围见 [迁移说明](docs/neocari-renderer.md)。

### 模型文件 (`models/`)

角色模型以 **Zstd 压缩 tar 归档**（`.zst` 文件）形式存储。放置方式二选一：

- **打包进 APK**：放到 `models/<characterId>.zst`，Gradle 会自动打包进 assets
- **运行时下载**：不打包，应用启动后自动从 ModelScope CDN 下载到本地（需要网络权限）

模型归档内结构示例：
```
<characterId>.zst
  └── <costumeId>/
      ├── character.png
      ├── <name>.model.json          # MOC2 模型配置
      ├── <name>.model3.json         # MOC3 模型配置
      ├── <name>.moc / <name>.moc3   # 二进制模型
      ├── textures/
      ├── motions/
      ├── expressions/
      └── sounds/
```

---

## 编译 APK

### 命令行

```bash
# 在项目根目录执行
./gradlew assembleDebug
```

产物路径：`app/build/outputs/apk/debug/app-debug.apk`

如果是 Windows：

```powershell
.\gradlew.bat assembleDebug
```

发布签名不再写入仓库。需要签名的 Release APK 时，请在用户级 `gradle.properties` 中配置
`BANDORI_RELEASE_STORE_FILE`、`BANDORI_RELEASE_STORE_PASSWORD`、
`BANDORI_RELEASE_KEY_ALIAS` 和 `BANDORI_RELEASE_KEY_PASSWORD`；未配置时仍可生成未签名的 Release APK。

### Android Studio

1. 用 Android Studio 打开项目根目录
2. 等待 Sync 完成（首次需下载依赖，喝杯茶等一等 🍵）
3. Build → Make Project 或直接点 Run

Gradle 构建时会自动：
- 将 `band.json`、`outfit.json`、`band_logo/`、`models/` 复制到生成 assets 目录
- 将 `icon.png` 复制为应用图标
- 然后通过 `cargo-ndk` 编译并打包 Rust `libbandoripet.so`

### 安装到设备

```bash
# 通过 adb 安装
adb install app/build/outputs/apk/debug/app-debug.apk

# 或者 Android Studio 里直接 Run（⌘R / Ctrl+R）
```

---

## 开发环境提示

### Windows 特别说明

- Gradle 调用 `cargo-ndk` 使用 NDK 交叉编译 Rust JNI 库，这个在 Windows 上没问题
- GitHub Actions 在 Ubuntu 上完成 Rust 检查、Android ARMv8 构建与 Kotlin 单元测试。

---

## 许可证

本项目基于 **GNU General Public License v3** 发布。详见 [LICENSE](LICENSE) 文件。

---

## 致谢

- [Neocari](https://github.com/HELPMEEADICE/Neocari) —— 纯 Rust Live2D 运行时（非官方 Core）
- [BANDORI-PET-LITE](https://github.com/HELPMEEADICE/BANDORI-PET-LITE) —— Neocari 适配和动画更新顺序参考
- [Live2D Cubism](https://www.live2d.com/) —— 赋予角色灵魂的 Live2D 技术
- [BanG Dream!](https://bang-dream.com/) —— 闪闪发光心动不已！
- 所有为 Bandori Live2D 模型整理做出贡献的社区成员

---

*キラキラドキドキ！*
