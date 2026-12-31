# 自動關機助手 (AutomaticShutdown)

以 Rust 與 [GPUI Kit](https://gpui-kit.com) 製作的 Windows 排程關機工具。

## 功能

一個「排程」由一個動作和三種可自由增減的模組組成，排程數量不限：

| 模組 | 選項 |
| --- | --- |
| 動作 | 關機、強制關機、重新啟動 |
| 觸發時間（可多個） | 指定日期時間、每年、每月、每週、每日、每 N 小時、每 N 分鐘 |
| 閒置條件（可多個） | 無操作時間（秒／分／時）；使用中則「等待到閒置」或「跳過本次」；可限制最長等待；可限定時段 |
| 提醒（可多個階段） | 提前時間；各自決定是否提供「取消」與「延後」（可自訂 1–3 個延後分鐘數） |

其他：系統匣常駐、暫停全部、測試模式（只記錄不關機）、登入時自動啟動、執行紀錄、系統服務。

## 使用

從 [Releases](https://github.com/BearLeonLight/AutomaticShutdown/releases) 下載 `AutomaticShutdown.exe`，放在固定的資料夾後直接執行，不需要解壓縮或安裝。
程式沒有數位簽章，Windows SmartScreen 可能會顯示警告。建議先開啟「設定 → 測試模式」試用。

預設關閉或最小化主視窗會隱藏至系統匣繼續執行（未儲存的編輯內容也會保留）；可在「設定 → 視窗與結束」調整按下關閉（X／Alt+F4）與最小化的行為，以及系統匣右鍵選單要分開顯示「結束程式（退出）」／「結束程式（退出、關閉服務）」，或改用單一「結束程式」選項。

| 參數 | 說明 |
| --- | --- |
| `--minimized` | 啟動時只顯示系統匣圖示 |
| `--dry-run` | 強制測試模式 |
| `--data-dir <資料夾>` | 改用其他資料夾存放設定與紀錄 |

設定與紀錄存放在 `C:\ProgramData\AutomaticShutdown`。

## 行為細節

- 電腦休眠時錯過的排程會略過，不會一喚醒就關機；休眠時間也不算閒置時間。
- 「等待到閒置」的排程在條件符合後，若有設定提醒，會再顯示 30 秒最後警告；期間一有操作就回到等待。
- 每小時／每分鐘的觸發在程式啟動後 5 分鐘內不作用，避免開機後立刻又被關機而無法使用電腦。
- 每月／每年指定的日期若不存在（例如 2 月 31 日），改在該月最後一天執行。
- 閒置是以鍵盤、滑鼠、觸控輸入判斷。**看影片或使用遊戲手把不算操作**，請把閒置時間設長，或保留提醒。
- 同一台電腦同時只有一個程式負責排程，閒置與提醒以執行程式的那位使用者為準。
- 系統服務只在**沒有任何人登入**時接手；有人登入時由桌面程式負責，因此結束程式後，有人登入期間排程不會執行。在設定中可安裝、移除、啟動或停止服務；停止服務會保留安裝，下次開機仍會隨 Windows 啟動。服務會安裝到 `C:\Program Files\AutomaticShutdown`，紀錄為該處的 `service.log`。更新程式後請在設定中移除再安裝一次服務。

## 專案結構

| 路徑 | 內容 |
| --- | --- |
| `crates/core` | 資料模型、排程計算、狀態機。不碰時鐘與系統，可完整測試 |
| `crates/platform` | Windows API：關機、閒置偵測、自動啟動、服務狀態 |
| `crates/app` | GPUI 介面與系統匣 |
| `crates/service` | Windows 服務（併入主程式，以 `service` 參數啟動） |
| `tools/shaders` | 交叉編譯時代替 `fxc.exe` 編譯 GPUI 著色器 |

## 建置（WSL / Ubuntu）

```bash
cargo install cargo-xwin
./scripts/setup-toolchain.sh   # 將 clang-cl、llvm-rc 解壓到 .toolchain/，不需要 sudo
./scripts/build-windows.sh     # 產生 dist/AutomaticShutdown.exe
cargo test                     # 核心測試，可在 Linux 執行
```

在 Windows 上原生建置需要 Visual Studio Build Tools 與 Windows SDK：
`cargo build --release -p autoshutdown-app`。

`AutomaticShutdown.exe service <install|uninstall|start|stop|simulate [資料夾]>` 可由命令列管理服務；其中 `simulate` 會在主控台模擬服務兩分鐘，永遠不會真的關機。

## 發布新版本

1. 修改 `Cargo.toml` 的 `version`，執行 `cargo check` 更新 `Cargo.lock`，並更新 `CHANGELOG.md`。
2. 提交後推送同版本的標籤，例如 `git tag v0.2.0 && git push origin main v0.2.0`。

GitHub Actions 會在 Windows 上編譯，並自動建立 Release，附上單一的 `AutomaticShutdown.exe`。
