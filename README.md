# tencent-cvm-xray-rs

纯 Rust 开发的 Android APK，用于复刻 `tencent_cvm_manager.py` 的全部功能：通过腾讯云 CVM 与 TAT（自动化助手）API 管理实例并一键部署 `xray-reality-install.sh`。

## 功能特性

- **100% 纯 Rust 架构**：基于 `eframe` / `egui` + `winit` (`NativeActivity`) + `cargo-apk2`（`has_code = false`，零 Java/Kotlin/Gradle 代码），内置 `rustls` 与纯 Rust TC3-HMAC-SHA256 签名。
- **完整复刻 `tencent_cvm_manager.py` 操作**：
  - `c`（创建并安装）：按启动模板创建 CVM 实例 -> 轮询 TAT Agent 上线 -> 下发内置 `xray-reality-install.sh` -> 轮询输出并提取 `vless://` 链接 -> 保存 `state.json` 并复制到剪贴板。
  - `r`（重跑脚本）：对指定或已保存的实例重新执行 TAT 脚本并刷新 VLESS 链接。
  - `l`（查询列表）：列出地域内所有 CVM 实例 ID、状态和公网 IP，点击即可设为当前实例。
  - `d`（销毁实例）：调用 `TerminateInstances` 销毁目标实例并更新本地状态。
- **凭证管理**：支持在应用内手动输入或粘贴 `SecretKey.csv` 导入 `SecretId` / `SecretKey`（仅保存在设备应用私有目录，不会写入仓库）。

## Android 17 APK Signature Scheme v3.2 签名

CI 使用 JDK 25 + Android SDK Build Tools `37.0.0`，通过 `scripts/sign_v3_2.sh` 执行三签名者配置：

1. **传统签名者 (`legacy-classical`)**：RSA 4096，兼容 Android 16 及以下版本（v2 / v3.0 / v3.1 回退）。
2. **混合经典签名者 (`hybrid-classical`)**：独立新 RSA 4096 密钥，通过 `classical-lineage.bin` 从传统密钥轮替，角色 `--hybrid-signer-role classical`。
3. **混合抗量子签名者 (`hybrid-pqc`)**：`ML-DSA-65` 抗量子密钥，通过 `pqc-lineage.bin` 从传统密钥轮替，角色 `--hybrid-signer-role pqc`。

### 使用持久化正式签名密钥（可选）

若未配置仓库 Secrets，CI 会自动生成临时三密钥 JKS 与两份 lineage 完成 v3.2 签名与 `apksigner verify` 校验。如需固定发布身份，可在仓库 **Settings -> Secrets and variables -> Actions** 中配置：

- `KEYSTORE_B64`：含上述 3 个别名的 JKS 文件 Base64
- `KEYSTORE_PASS`：Keystore 密码
- `CLASSICAL_LINEAGE_B64`：`classical-lineage.bin` 的 Base64
- `PQC_LINEAGE_B64`：`pqc-lineage.bin` 的 Base64

## GitHub Actions 说明

- 全部 Action 均使用最新版本：`actions/checkout@v7`、`actions/setup-java@v6`、`android-actions/setup-android@v4`、`dtolnay/rust-toolchain@stable`、`Swatinem/rust-cache@v2`、`actions/upload-artifact@v7`。
- 使用 `actions/upload-artifact@v7` 的 `archive: false` 特性，直接上传未打包 ZIP 的单个 APK 文件 `tencent-cvm-xray-v3.2-signed.apk`。
