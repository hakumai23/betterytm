# BetterYTM 実装計画書（BitChord マルチプラットフォーム再構築計画）

## 1. Goal Description & 合意済み設計方針

本計画は、オープンソースの YouTube Music クライアント **BitChord**（Android 本家 [`kushagrasinghx/BitChord`](https://github.com/kushagrasinghx/BitChord) および Apple 移植版 [`bagumamartin/BitChord`](https://github.com/bagumamartin/BitChord)、PC 版 [`aaditya079/BitChord-PC`](https://github.com/aaditya079/BitChord-PC)）の設計・機能・画面体験を参考にしつつ、**単一のコードベース基盤から iOS・Linux（および将来の他OS）へ展開できる独自クライアント「BetterYTM」** を新規構築するための技術設計書です。

インタビューを通じて確定した設計方針は以下の通りです。

| 設計項目 | 確定した方針 |
| :--- | :--- |
| **対象プラットフォーム** | 初期ターゲットは **iOS（サイドロード個人利用）** と **Linux（Arch Linux 含む汎用デスクトップ）**。将来的に macOS / Windows / Android へ拡張可能な構成。 |
| **UI / コア技術スタック** | **Flutter + Rust (`flutter_rust_bridge` v2 / Cargokit)**。UI は Flutter で共通化し、ネットワーク・InnerTube・歌詞取得・音声再生/DSP・ローカルDBを Rust に集約。 |
| **公開形態・ライセンス** | **Public リポジトリ / GPLv3**。本家・Apple版（いずれも GPLv3）の仕様・設計・アルゴリズムを遠慮なく参照・移植しつつ、GitHub Actions の標準 `macos-latest` ランナー無料枠を活用。 |
| **機能再現スコープ** | **フル再現ロードマップ（Phase 0〜4 の段階分割）**。コア再生・歌詞・高度オーディオ・外部互換（モジュール / Listen Together / Automix）まで段階的に網羅。 |
| **音声再生・DSPエンジン** | **自前 Rust Float32 DSP グラフ + `symphonia`（+ bundled Opus）+ `cpal` 出力**。iOS は `AVAudioSession` / `MPNowPlayingInfoCenter`、Linux は `MPRIS2` のみ薄くOS統合。 |
| **YTM 認証 & PO Token** | **クライアント完結型＋多層フォールバック**。Rust InnerTube + `rquickjs`（n/sig復号）+ アプリ内 WebView（Cookieログイン & PO Token生成）+ 設定での外部 PO Token サーバー URL 差し替え対応。 |
| **歌詞パイプライン** | **BitChord 準拠フル10プロバイダ互換**（優先度・ON/OFF・URL上書き・SQLiteキャッシュ）+ TTML音節/単語同期 & LRC パーサー + Google翻訳バッチ互換 + 任意 AI翻訳（Gemini/OpenAI互換）。 |
| **UI & MV 再生** | **レスポンシブ Apple Music 風 UI**（iOSボトムバー / Linux左サイドバー＋広域歌詞）+ **ハイブリッド MV 再生**（通常音楽は Rust DSP、MV 切替時のみ `media_kit` 等）。 |
| **Automix 解析方式** | **OS別ハイブリッド解析**。`BeatAnalyzer` 境界を設け、iOS は **Core ML（Neural Engine）**、Linux は **Rust DSP / 純Rust解析** を使用し、タイムストレッチ・クロスEQは Rust 共通DSPで統一。 |
| **外部モジュール / 同期** | **本家 BitChord 完全互換プロトコル**（外部ソース `manifest.json` + `/search` + `/stream`、Listen Together `bitchord.v1` WebSocket + 本家 Go サーバー接続互換）。 |
| **CI/CD & 配布形式** | GitHub Actions により **iOS 未署名 `.ipa`**（AltStore / SideStore / Sideloadly / Xcode署名用）、**Linux AppImage & `.tar.gz`**、および **Arch Linux パッケージ（`PKGBUILD` / `.pkg.tar.zst`）** を生成。 |

---

## 2. User Review Required（重要リスク・事前確認事項）

> [!WARNING]
> **YouTube Music (InnerTube / PO Token) の仕様追従リスク**
> YouTube は `player.js` の署名スクランブル（`n` パラメータ / `signatureCipher`）および BotGuard / Proof-of-Origin (PO) Token の要求を予告なく変更します。
> 本設計では `rquickjs` によるローカル JS ソルバ + アプリ内 WebView での生成 + 外部 PO Token プロバイダ URL 指定の 3 層で耐性を確保しますが、クライアント層の継続的なメンテナンス（InnerTube クライアント定義や JS 抽出ロジックの更新）は運用上の前提となります。

> [!IMPORTANT]
> **iOS サイドロードとバックグラウンドオーディオ / Core ML の制約**
> - **App Store 非配信・7日署名問題**: 無料 Apple ID での AltStore / SideStore サイドロードは 7 日ごとの再署名が必要です（有料 Developer アカウントまたは手元 Mac の Xcode 経由でも個人ビルド可能）。
> - **USB DAC Bit-Perfect 出力**: Android 14+ のようなアプリ側排他 USB DAC 直結 API が iOS には存在しないため、Bit-Perfect 出力は Linux（ALSA direct / PipeWire 排他設定時）を主対象とし、iOS では CoreAudio の利用可能な最高サンプルレート出力に留めます。
> - **GPLv3 と iOS**: ソースコードおよびビルド手順を公開し、CI では未署名 `.ipa` を配布してユーザー自身が署名・インストールする形態（`bagumamartin/BitChord` と同方式）を採ります。

> [!CAUTION]
> **Linux 版におけるアプリ内 WebView（WPE WebKit）のシステム依存**
> Google ログイン Cookie 取得および WebView フォールバック PO Token 生成に `flutter_inappwebview` を使う場合、Linux では **`wpewebkit` および `libwpe`** が必要です（特に Arch Linux では `wpewebkit` と `libwpe` のバージョン整合や AUR 依存に注意が必要）。
> AppImage バンドル時はこれら依存ライブラリの同梱可否、または認証専用フォールバックとして軽量なシステム `webkit2gtk-4.1` サブプロセスを使う逃げ道を用意するかを Phase 1 実装時に実機検証します。

> [!NOTE]
> **現在のローカル開発環境（確認済み）**
> - OS: Arch Linux (`7.3.7-2-cachyos`, `x86_64`)
> - 導入済みツール: `git 2.56.1`, `rustc 1.97.1`, `cargo 1.97.1`, `cmake 4.5.1`, `clang 23.1.7`, `ninja 1.13.2`, `makepkg 7.1.0`, `pkg-config 3.0.11`
> - **未導入（Phase 0 で導入が必要）**: `flutter` / `dart` SDK、`flutter_rust_bridge_codegen`、Linux デスクトップ向け開発依存（`gtk3`, `alsa-lib`, `wpewebkit`, `mpv` 等）。

---

## 3. リファレンス対応表（何をどこから参考にするか）

実装開始前に参照すべき既存リポジトリと各コンポーネントの対応関係です。

| 対象領域 | 主な参考元（すべて GPLv3 等 OSS） | 参照する設計・仕様ポイント |
| :--- | :--- | :--- |
| **全体機能・UIレイアウト・Haze** | `kushagrasinghx/BitChord` | Apple Music 風プレイヤー構成、動的カラー抽出、ソース設定画面、キュー/プレイリストUI、モジュール設定画面 |
| **InnerTube 解決・切替** | `kushagrasinghx/BitChord` (`InnerTubeX`)<br>`rustypipe` / `rustypipe-botguard` | クライアント優先順位フォールバック、音声トラック間のバージョン切替と再生位置アライメント、`rustypipe-botguard` の BotGuard/PO Token 解決設計 |
| **歌詞プロバイダ & 翻訳** | `kushagrasinghx/BitChord` (`docs/LYRICS_TRANSLATION.md`, lyrics data modules)<br>`better-lyrics/api`, `ibratabian17/LyricsPlus`, `better-lyrics/unison`, `binimum` | 10プロバイダ（`lrc.red`, `BiniLyrics`, `BetterLyrics`, `LyricsPlus`, `SimpMusic`, `Unison`, `Megalobiz`, `KuGou`, `LRCLIB`, `Genius`）の検索パラメータとレスポンス形式、TTML パース、私有文字デリミタ・3,500文字バッチ翻訳アルゴリズム |
| **Rust 音声エンジン** | `bagumamartin/BitChord` (`native-core`)<br>`aaditya079/BitChord-PC` | `symphonia` + bundled Opus (`cmake`) + `cpal` による Float32 DSP パイプライン、ギャップレス・クロスフェード、10バンド EQ、スペクトラム解析 |
| **Automix (Core ML)** | `bagumamartin/BitChord` | Core ML によるビート・ダウンビート検出、ボーカル衝突回避、ビートグリッド上のテンポ同期・ベースハンドオーバー遷移ロジック |
| **外部ソース & Listen Together** | `kushagrasinghx/BitChord` (`manifest.json` 仕様, `/backend`) | 外部ソースモジュールの JSON マニフェスト・`/search`・`/stream/{id}` 仕様、Go 製 WebSocket サーバー（`bitchord.v1` サブプロトコル、NTP 風クロック同期） |
| **iOS ビルド & サイドロード** | `bagumamartin/BitChord` (`scripts/`, `AppleApp/`) | `rustup` iOS ターゲット設定、未署名 `.ipa` パッケージング手順、AltStore / SideStore 上書き更新の注意 |

---

## 4. 全体アーキテクチャ & リポジトリ構成

### 4.1 システム全体図

```mermaid
flowchart TB
    subgraph UI["Flutter Presentation & OS Integration Layer (Dart)"]
        Shell["Responsive App Shell<br/>(iOS BottomBar / Linux Sidebar)"]
        LyricsUI["Lyrics Canvas & Renderer<br/>(TTML Word Sync / Karaokes / Translation)"]
        ShaderBG["Apple Music-style Backdrop<br/>(FragmentShader + BackdropFilter)"]
        WebViewAuth["InAppWebView<br/>(Google Login Cookie & PO Token Fallback)"]
        MVPlayer["Hybrid Video Layer<br/>(media_kit for MV Mode)"]
        SysMedia["OS Media Session<br/>(audio_service / iOS NowPlaying / Linux MPRIS2)"]
        iOSCoreML["iOS Swift Bridge<br/>(AVAudioSession / Core ML BeatAnalyzer)"]
    end

    subgraph Bridge["FFI Glue"]
        FRB["flutter_rust_bridge v2 (Cargokit)<br/>Commands & Reactive Streams"]
    end

    subgraph Rust["Rust Shared Core (crates/betterytm-core)"]
        YTM["InnerTube & Auth Engine<br/>(rquickjs cipher solver + PO Token cache)"]
        Lyrics["Lyrics & Translation Engine<br/>(10 Providers + TTML/LRC Parser + Batch Translator)"]
        Addons["External Sources & Integrations<br/>(manifest.json Addons, WebDAV, Spotify Import, Last.fm/ListenBrainz, Discord IPC)"]
        Party["Listen Together Client<br/>(bitchord.v1 WebSocket + Clock Sync)"]
        Storage["SQLite Store & Offline Tagging<br/>(sqlx/rusqlite + lofty tagger)"]
        AudioEngine["Float32 DSP Audio Engine<br/>(Symphonia + Opus + RingBuffer + 10-band EQ + Crossfade + Automix Mixer)"]
        BeatTrait["BeatAnalyzer Trait<br/>(Linux Rust DSP/ML | iOS Core ML Callback)"]
        Output["cpal Hardware Output<br/>(iOS CoreAudio / Linux ALSA & PipeWire)"]
    end

    Shell --> FRB
    LyricsUI --> FRB
    WebViewAuth -->|Cookies / PO Token| FRB
    SysMedia <--> FRB
    iOSCoreML <-->|FFI / MethodChannel| BeatTrait
    FRB <--> YTM
    FRB <--> Lyrics
    FRB <--> Addons
    FRB <--> Party
    FRB <--> Storage
    FRB <--> AudioEngine
    AudioEngine <--> BeatTrait
    AudioEngine --> Output
```

### 4.2 ディレクトリ構成（計画案）

```text
betterytm/
├── Plan.md
├── LICENSE                          # GPL-3.0
├── Cargo.toml                       # Rust workspace
├── rust/
│   └── betterytm_core/
│       ├── Cargo.toml
│       ├── build.rs                 # Opus / Signalsmith Stretch 等のネイティブ連携
│       └── src/
│           ├── lib.rs
│           ├── api/                 # flutter_rust_bridge 公開API群
│           ├── innertube/           # YTMクライアント, rquickjs署名解決, PO Token
│           ├── lyrics/              # 10プロバイダ, TTML/LRCパーサー, バッチ翻訳
│           ├── audio/               # Symphonia/Opusデコーダ, Float32 DSPグラフ, EQ, cpal, Automixミキサー
│           ├── analysis/            # BeatAnalyzer trait & Linux DSP/ML 実装
│           ├── sources/             # 外部ロスレスモジュール(manifest.json), WebDAV, ローカルスキャン
│           ├── sync/                # Listen Together (bitchord.v1), Last.fm, ListenBrainz, Spotify取込
│           ├── desktop/             # Discord Rich Presence (Linux Unix IPC)
│           └── storage/             # SQLiteマイグレーション, キャッシュ, loftyタグ埋め込み
├── pubspec.yaml                     # Flutter アプリ定義
├── flutter_rust_bridge.yaml         # FRB v2 codegen 設定
├── lib/
│   ├── main.dart
│   ├── src/rust/                    # FRB 自動生成バインディング
│   ├── app/                         # ルーティング, テーマ, 動的カラー抽出, シェーダ背景
│   ├── features/
│   │   ├── home/                    # ホーム, 検索, アーティスト/アルバム詳細
│   │   ├── library/                 # ライブラリ, プレイリスト, オフライン, ローカル/WebDAV, Spotify取込
│   │   ├── player/                  # ミニプレイヤー, フルプレイヤー, キュー, MV切替, EQ UI
│   │   ├── lyrics/                  # TTML音節アニメーション表示, 翻訳・音訳トグル, 歌詞共有カード
│   │   ├── party/                   # Listen Together ルーム作成・参加UI
│   │   └── settings/                # プロバイダ優先度, ソースモジュール管理, 翻訳/PO Token設定
│   └── platform/                    # audio_service / MPRIS / WebView / iOS Core ML 連携ブリッジ
├── shaders/
│   └── mesh_backdrop.frag           # Apple Music風 動的メッシュグラデーションシェーダ
├── ios/
│   ├── Runner/
│   │   ├── Info.plist               # UIBackgroundModes: audio
│   │   ├── AudioBridge.swift        # AVAudioSession設定, 割り込み復帰
│   │   └── CoreMLBeatAnalyzer.swift # Neural Engine ビート/ダウンビート解析ブリッジ
│   └── Podfile
├── linux/                           # Flutter Linuxランナー, デスクトップファイル, アイコン
├── packaging/
│   ├── arch/
│   │   └── PKGBUILD                 # Arch Linux パッケージ定義
│   └── appimage/                    # AppImage ビルドスクリプト・AppDir設定
└── .github/workflows/
    ├── ci.yml                       # PR/Push: cargo test, flutter analyze, flutter test
    └── release.yml                  # Tag/Manual: iOS未署名IPA, Linux AppImage/tar.gz, Arch pkg.tar.zst
```

---

## 5. 詳細技術設計（コンポーネント別）

### 5.1 Rust コア & 音声再生エンジン (`audio/` & `innertube/`)

#### 5.1.1 InnerTube & 多層 PO Token / 署名解決
1. **API クライアント層**:
   - `reqwest` (rustls-tls) による HTTP/2 通信。
   - 匿名モードとログインモード（アプリ内 WebView から抽出した Google Cookie + `SAPISIDHASH` ヘッダ計算）を両立。
   - `InnerTubeX` 設計を参考に、メインストリーム取得失敗時（年齢制限・地域制限・403）に複数クライアントプロファイル（`WEB_REMIX`, `IOS`, `ANDROID_VR`, `TVHTML5` 等）へ自動フォールバック。
   - 曲の別バージョン切替（Audio/Video切替や外部ソース切替）時の再生位置シーク補正（オフセットアライメント）。
2. **Cipher / `n` パラメータ復号**:
   - `rquickjs`（組み込み QuickJS）で YouTube `player.js` から抽出した変換関数をサンドボックス実行し、URL 署名および `n` スロットルを解決。
3. **PO Token 3層取得戦略**:
   - **L1 (自動生成)**: `rustypipe-botguard` 方式またはヘッドレス/非表示 WebView インスタンス経由でページセッションに紐づく PO Token を生成・メモリ/SQLite キャッシュ。
   - **L2 (設定フォールバック)**: ユーザー設定で外部 PO Token サーバー（`bgutil-ytdlp-pot-provider` 等互換 HTTP エンドポイント）の URL を指定できる画面を用意し、L1 がブロックされた場合に自動委譲。
   - **L3 (クライアント切替)**: PO Token 非必須のクライアントプロファイルへ一時フォールバック。

#### 5.1.2 自前 Float32 DSP パイプライン & 出力
* **入力ソース抽象 (`ByteStreamSource`)**:
  - HTTP Range 分割ストリーミング（プリフェッチリングバッファ＋チャンクキャッシュ）
  - ローカルファイル / オフラインキャッシュ / WebDAV（HTTP Range GET）
* **デコーダ層**:
  - `symphonia` (`flac`, `alac`, `aac`, `mp3`, `vorbis`, `isomp4`, `ogg`, `wav`)
  - **Opus 対応**: `symphonia` の標準 Opus 対応状況または YouTube WebM/Opus (`itag 251`) の確実な再生のため、ビルド時に CMake 経由で `opus`（`audiopus` / `opus-sys` 等、Apple版 BitChord と同手法）または `symphonia-opus` 実装を組み込み、全フォーマットを **48kHz / ネイティブレート Float32 インターリーブまたはプラナー PCM** へ正規化。
* **DSP グラフ（リアルタイムオーディオコールバック外での事前デコード＋ロックフリーリングバッファ）**:
  - **デュアルデッキ構造（Deck A / Deck B）**: ギャップレス再生（次曲のデコーダを先行オープンしてサンプル境界ゼロ遅延で接続）およびクロスフェード / Automix の同時ミキシングを実現。
  - **10バンド・パラメトリック/グラフィック EQ**: Biquad フィルタカスケード（プリアンプ・リミッタ内蔵でクリッピング防止）。
  - **リアルタイム FFT 解析**: 再生中の PCM フレームから 16〜32 バンドのスペクトラムデータおよび音量エンベロープを抽出し、間引いたストリームで Flutter UI のビジュアライザや歌詞・アニメーションへ送信。
* **ハードウェア出力 (`cpal`)**:
  - **iOS**: CoreAudio 経由で出力。Swift 側 `AudioBridge.swift` で `AVAudioSession` カテゴリを `.playback` に設定し、割り込み（電話・他アプリ）とルート変更（イヤホン抜去時の一時停止）を監視。
  - **Linux**: `cpal` ALSA/PipeWire バックエンドを使用。通常は PipeWire (Pulse互換/ALSAプラグイン) でシームレス共存し、設定で「排他・高音質優先デバイス選択（Bit-Perfect 志向）」を有効にした場合は ALSA ハードウェアデバイスを直接オープンし、可能な限りリサンプリングを回避。

#### 5.1.3 オフラインダウンロード & メタデータ埋込
* Rust 側バックグラウンドタスクキューでダウンロードを実行（進捗を FRB Stream で UI 通知）。
* ダウンロードした音声ファイル（M4A / Opus / FLAC）に対し **`lofty`** クレートを用いてタイトル・アーティスト・アルバム・トラック番号・アルバムアートワーク・同期歌詞タグを直接埋め込み、SQLite 上のローカルインデックスと同期。

---

### 5.2 歌詞取得・同期・翻訳パイプライン（重点設計）

ユーザーが特に重視する領域であり、本家 `kushagrasinghx/BitChord` の設計を最大限に踏襲・整理します。

#### 5.2.1 統一歌詞データモデル（Rust → Flutter）

```rust
pub enum SyncGranularity {
    None,          // Plain text (Genius等)
    Line,          // 行同期 (標準 LRC)
    WordSyllable,  // 単語・音節同期 (TTML / Enhanced LRC)
}

pub struct LyricSpan {
    pub text: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub is_background: bool, // TTML ttm:role="x-bg" 対応
}

pub struct LyricLine {
    pub id: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,                // 行全体テキスト
    pub spans: Vec<LyricSpan>,       // 音節/単語スパン（空なら行単位）
    pub agent: Option<String>,       // デュエットパート識別 (v1/v2 等)
    pub transliteration: Option<String>, // 発音/ローマ字等 (プロバイダ付属または変換)
    pub translation: Option<String>, // 翻訳結果（元タイムスタンプを完全保持）
    pub is_instrumental: bool,       // 間奏スロット（翻訳対象外）
}
```

#### 5.2.2 10プロバイダ・カスケードアーキテクチャ
各プロバイダを `LyricsProvider` トレイトで統一し、**検索クエリ正規化**（タイトルから `(Official Video)`, `(feat. ...)` 等のノイズ除去と純粋タイトル抽出、トラック長 `duration_ms` の許容誤差チェック ±2〜5秒、ISRC 利用可否）を共通化します。

| 優先順(初期値) | プロバイダ名 | 主な取得形式 | 参照仕様・特徴 / URL上書き対応 |
| :---: | :--- | :--- | :--- |
| 1 | **BiniLyrics** | TTML (音節同期) | `lyrics-api.binimum.org` 系。track/artist/album/duration ベースで Apple Music 風 TTML を取得。**URL設定上書き可** |
| 2 | **BetterLyrics** | TTML (音節同期) | `better-lyrics/api` (`/getLyrics?a=...&s=...` 等)。CJK や TTML フォールバックに強い。**URL設定上書き可** |
| 3 | **LyricsPlus** | TTML / JSON (音節同期) | `ibratabian17/LyricsPlus` (`/v1/ttml/get`, `/v2/lyrics/get`)。**URL設定上書き可** |
| 4 | **lrc.red** | TTML / LRC | ISRC / メタデータベースの単語・行同期データベース。**URL設定上書き可** |
| 5 | **SimpMusic** | Rich LRC / Line LRC | SimpMusic 歌詞 API（コミュニティ投稿・同期歌詞）。**URL設定上書き可** |
| 6 | **Unison** | Time-synced | `better-lyrics/unison` コミュニティクラウドソース API。**URL設定上書き可** |
| 7 | **LRCLIB** | LRC / Plain | オープンかつ高速な高信頼 DB（`/api/get` + `/api/search`、duration スコアリング）。 |
| 8 | **KuGou** | KRC / LRC | アジア圏・ボカロ・J-POP/C-POP 楽曲のカバー率が高い検索＋LRC取得。 |
| 9 | **Megalobiz** | LRC | スクレイピング/検索ベースの同期歌詞フォールバック（無効化トグル対応）。 |
| 10 | **Genius** | Plain | 最終フォールバックとしての未同期フル歌詞＋楽曲解説メタ。 |

* **ユーザー制御**: 設定画面から **ドラッグ＆ドロップによる優先順位変更、個別 ON/OFF、プロバイダ手動切替（曲再生画面からも「別の歌詞ソースを試す」で即時切替）、プロバイダ別ベース URL カスタム（自前ホストサーバーへの差し替え）** を提供。
* **SQLite キャッシュ**: `(track_key, provider_id, source_hash)` をキーに、生 TTML/LRC 文字列と翻訳結果をローカル DB に永続キャッシュ。オフライン曲でも再取得なしでワード同期・翻訳を表示可能。

#### 5.2.3 TTML / Enhanced LRC パーサー & ライブ翻訳パイプライン
1. **TTML XML パーサー (`quick-xml` 使用)**:
   - `<div>` / `<p begin="..." end="..." ttm:agent="...">` / `<span begin="..." end="...">` の時間形式（`mm:ss.mmm`, `hh:mm:ss.fff`, `123.45s` 等）をすべてミリ秒へ統一パース。
   - `ttm:role="x-bg"`（括弧内コーラス等のバックグラウンドボーカル）やエージェント別（左右アライン用のデュエット話者）を正確にタグ付け。
   - 空白や無音区間（5秒以上等のギャップ）を検出し `is_instrumental` スロットとして間奏ドットアニメーション用に保持。
2. **ライブ翻訳パイプライン（本家 `docs/LYRICS_TRANSLATION.md` 完全準拠＋拡張）**:
   - **スロット構築**: 空行・間奏行は翻訳対象から除外して保持。通常行・セクションラベル・背景ボーカルを独立したテキストスロットとして抽出。
   - **バッチ化**: 私有領域 Unicode 文字（Private Use Area デリミタ、例: `\uE000` 等の区切りマーカー）を使い、**1リクエストあたり最大 3,500 文字**までまとめて結合してリクエスト回数を最小化。
   - **並行制御とキャンセル**: **最大同時 2 リクエスト**までに制限してオーディオストリーミング帯域を圧迫せず、**12 秒タイムアウト**を設定。曲変更・歌詞ソース切替・言語変更が発生したら `CancellationToken` で即座に進行中タスクを破棄。
   - **翻訳プロバイダ切替**:
     - デフォルト: 本家同様の **Google 翻訳軽量 HTTPS エンドポイント（`sl=auto`）**（APIキー不要で即動作）。
     - 拡張オプション: ユーザーが設定で API キー・エンドポイントを入力した場合のみ **OpenAI 互換 / Gemini API** での文脈考慮翻訳・日本語フリガナ/ローマ字生成へ切替可能。
   - 翻訳完了後、元の `LyricLine` の `start_ms`/`end_ms`/`spans` 構造に 1対1 で `translation` を紐付けるため、スクロール追従と単語ハイライトが一切崩れない（元の単語進行ペースを翻訳行のグラデーションスイープに投影する本家表現も Flutter 側で再現）。

---

### 5.3 OS ネイティブ統合 & ハイブリッド MV / Automix

1. **システムメディアセッション統合**:
   - Flutter 側で `audio_service` + `audio_session` (iOS) + `audio_service_mpris` (Linux) を導入し、実再生コマンド（Play / Pause / Seek / Next / Prev）を Rust `AudioEngine` へ転送。
   - これにより、iOS のロック画面・コントロールセンター・AirPods 操作と、Linux（Hyprland / Waybar / GNOME / KDE）の MPRIS2 メディアウィジェット・ハードウェアメディアキーが統一された状態で機能。
2. **Discord Rich Presence (Linux)**:
   - Rust 側 `discord-rich-presence` 実装（もしくは `$XDG_RUNTIME_DIR/discord-ipc-*` および Flatpak Discord ソケット `$XDG_RUNTIME_DIR/app/com.discordapp.Discord/discord-ipc-*` を探索する軽量 IPC クライアント）により、再生中の曲名・アーティスト・アルバムアート・経過時間バーをリアルタイム表示。
3. **ハイブリッド MV 再生**:
   - 再生画面上の「Song / Video」トグルで切替。
   - Song モード時は Rust Float32 DSP が再生（最高音質・EQ・クロスフェード・バックグラウンド維持）。
   - Video モードへ切り替えた瞬間、現在の再生位置 `position_ms` を引き継いで `media_kit`（内部 `libmpv`）で YouTube 映像＋音声ストリームを同期再生。Song へ戻す際も位置を引き継いで Rust 側へシームレス復帰。
4. **Automix（Phase 4: OS別ハイブリッド解析）**:
   - Rust 側に共通トレイト `BeatAnalyzer` を定義：
     ```rust
     pub struct BeatAnalysis {
         pub bpm: f32,
         pub beat_timestamps_ms: Vec<u64>,
         pub downbeat_timestamps_ms: Vec<u64>,
         pub transition_out_ms: u64,
         pub transition_in_ms: u64,
         pub vocal_activity_curve: Vec<f32>,
     }
     ```
   - **iOS 実装**: `CoreMLBeatAnalyzer.swift` が Apple Neural Engine 上で軽量 Beat/Downbeat モデル（任意ダウンロード方式、未導入時は即座に Rust DSP フォールバック）を実行し、結果を FFI 経由で Rust へ返却＋SQLite キャッシュ。
   - **Linux 実装**: Rust 側でオンセット/スペクトラルフラックス＋自己相関テンポ解析（または設定により `beat-this` + `rten` 純 Rust 推論）を実行して SQLite キャッシュ。
   - **タイムストレッチ & ミキシング（OS共通 Rust DSP）**: 曲終盤のトランジション区間に入ると、`signalsmith-stretch`（または `timestretch`）が次曲の BPM を現曲 BPM に滑らかに合わせながら、ローパス/ハイパス（ベースハンドオーバー）とボーカル帯域チェック付きクロスフェードを実行し、拍に合わせて通常テンポへ戻す。

---

### 5.4 外部互換モジュール・Listen Together・外部連携

1. **外部ロスレスモジュール（BitChord Sources 互換）**:
   - 設定画面からモジュールのベース URL を登録し、`GET {base}/manifest.json` を検証（`id`, `name`, `version`, `resources`, `allowDownloads`, `checkValidLossless`, `settings` スキーマを解析）。
   - 楽曲再生時、有効なモジュールに対し `GET {base}/search?q={title} {artist}&...` でマッチング候補を検索（タイトル・アーティスト・曲長の類似度スコアで自動一致判定）し、`GET {base}/stream/{id}` から FLAC/ALAC ストリームを取得。失敗・未発見時は透過的に YouTube Music へフォールバック。
2. **Listen Together（BitChord `bitchord.v1` 互換）**:
   - 接続先サーバー URL を設定可能（本家 Go 製 `backend/` をセルフホストして接続可能）。
   - `POST /api/parties`（ルーム作成・6文字コード発行）、`POST /api/parties/{code}/join`、WebSocket `/ws/parties/{code}`（`Authorization: Bearer <token>` および `Sec-WebSocket-Protocol: bitchord.v1, bitchord.token.<token>` 対応）。
   - 定期 Ping/Pong により NTP 風 `clockOffset` を算出し、`positionMs + max(0, serverNow - anchorMs)` に対して 100ms 以上のドリフトが発生した場合のみ微小速度補正またはシークで同期を維持。
3. **ネットワークストレージ & 外部サービス連携**:
   - **WebDAV**: 純 Rust（`reqwest` + XML `PROPFIND` パース + Basic/Bearer 認証）により iOS/Linux 両方でリモートライブラリをブラウズ＆Range ストリーミング。
   - **ローカル音楽スキャン**: 指定フォルダ（Linux 任意ディレクトリ / iOS Files アプリ連携フォルダ）を走査し、`lofty` でタグ・カバーアートを抽出して即座にオフライン検索可能化。
   - **Spotify インポート / 連携**: 公開プレイリストリンクまたは OAuth トークンからトラックリストを取得し、Rust 並列タスク（レート制御付き）で YouTube Music 曲へ自動マッチング（1,000〜3,000曲規模の大規模プレイリストでもフリーズしないようバッチページネーション＋SQLite 逐次保存）。
   - **Scrobbling**: **Last.fm**（API Key/Secret + Session Auth）および **ListenBrainz**（User Token）へ「Now Playing」通知と「50%または4分再生到達時」の Scrobble 送信（オフライン時はキューに溜めてオンライン復帰時に再送）。

---

### 5.5 Flutter UI & シェーダ設計

* **Apple Music 風ビジュアル基盤**:
  - Rust または Isolate 側でアルバムアートの代表色（4〜6色パレット）を抽出し、カスタムフラグメントシェーダ（`shaders/mesh_backdrop.frag`）へ渡して滑らかに揺らぐ動的メッシュ背景を描画。
  - ミニプレイヤー、ナビゲーションバー、コントロールシートには `BackdropFilter` によるすりガラス質感（Blur + 半透明ティント）を適用。
* **レスポンシブ・レイアウト**:
  - **モバイル幅（iOS / 狭幅ウィンドウ）**: 下部フローティングガラスバー + タップ/ドラッグで全画面プレイヤー展開（ジャケット / 歌詞 / キューの滑らかなモーフ遷移）。
  - **デスクトップ幅（Linux / iPad）**: 左固定ナビゲーションサイドバー + 中央コンテンツ + 右（またはプレイヤー展開時 2ペイン）での常時歌詞・キュー表示、キーボードショートカット（Space再生/停止、左右シーク、検索フォーカス等）。
* **ワード同期歌詞 UI**:
  - 現在行の自動中央スムーズスクロール（手動スクロール時は一時追従停止し、「同期に戻る」ボタン表示）。
  - 音節スパンごとの滑らかな進捗グラデーション塗りつぶし・微細な拡大・グロー演出（60〜120fps `Ticker` 駆動、Rust 側の補間済み再生位置と同期）。
  - 原文下に翻訳行（または音訳）を併記し、原文の進行率を翻訳行ハイライトへ投影。歌詞カード画像生成＆シェア機能も実装。

---

## 6. 段階的実装ロードマップ（Phase 0 〜 Phase 4）

### Phase 0: 開発基盤 & スケルトン構築
- **環境準備（ローカル Arch Linux / Mac）**:
  - Flutter SDK インストール（例: `fvm` または公式 tarball / AUR `flutter`）＋ `flutter_rust_bridge_codegen` 導入。
  - Linux 依存導入（`gtk3`, `alsa-lib`, `pipewire-alsa`, `clang`, `cmake`, `ninja`, `wpewebkit`, `libwpe`, `mpv`）。
  - Mac 側での Xcode / CocoaPods / `rustup target add aarch64-apple-ios aarch64-apple-ios-sim` 準備。
- **新規ファイル群**:
  - `[NEW] Cargo.toml`, `[NEW] rust/betterytm_core/Cargo.toml`, `[NEW] pubspec.yaml`, `[NEW] flutter_rust_bridge.yaml`
  - `[NEW] lib/main.dart`, `[NEW] rust/betterytm_core/src/lib.rs`
  - `[NEW] .github/workflows/ci.yml`（Lint / Unit Test の土台）
- **完了基準**: iOS シミュレータ/実機および Arch Linux デスクトップで Flutter UI から Rust 関数を双方向（Command + Stream）呼び出しでき、テスト音が鳴ること。

### Phase 1: コア YTM クライアント・再生エンジン・基本UI（MVP）
- **Rust コア**:
  - `[NEW] rust/betterytm_core/src/innertube/`（匿名検索・ホーム・アルバム・アーティスト・プレイリスト、`rquickjs` cipher解決、PO Token 3層取得）
  - `[NEW] rust/betterytm_core/src/audio/`（Symphonia + Opus デコーダ、HTTP Range プリフェッチ、デュアルデッキギャップレス再生、`cpal` 出力）
  - `[NEW] rust/betterytm_core/src/storage/`（SQLite 履歴・キュー・お気に入り・認証Cookie暗号化保存）
- **Flutter & OS連携**:
  - `[NEW] lib/app/`, `[NEW] shaders/mesh_backdrop.frag`, `[NEW] lib/features/home/`, `[NEW] lib/features/player/`
  - `[NEW] lib/platform/`（`flutter_inappwebview` による Google ログイン & Cookie抽出、`audio_service` + `audio_service_mpris` + `audio_session`）
  - `[NEW] ios/Runner/AudioBridge.swift`, `[NEW] ios/Runner/Info.plist`
- **完了基準**: Google ログイン状態で自分のライブラリ/プレイリストを表示し、YTM の曲を iOS バックグラウンドおよび Linux（Wayland/Hyprland + PipeWire + MPRIS2）でギャップレス連続再生できること。

### Phase 2: 歌詞エンジン完全再現 & オフライン・ライブラリ拡張
- **歌詞パイプライン**:
  - `[NEW] rust/betterytm_core/src/lyrics/`（10プロバイダ全てのアダプタ、TTML XML パーサー、Enhanced LRC パーサー、クエリ正規化、SQLite キャッシュ、`LyricsTranslation` バッチ翻訳＋任意 AI 翻訳）
  - `[NEW] lib/features/lyrics/`（ワード/音節レベルアニメーション、背景ボーカル、翻訳併記、ソース手動切替、歌詞シェアカード）
- **オフライン & ライブラリ**:
  - オフラインダウンロードマネージャー ＋ `lofty` タグ/アートワーク埋め込み
  - ローカルフォルダ音楽スキャン & WebDAV クライアント (`[NEW] rust/betterytm_core/src/sources/webdav.rs`)
- **完了基準**: TTML ワード同期歌詞とバッチ翻訳が iOS/Linux で滑らかに動作し、オフライン保存・ローカル再生・WebDAV ストリーミングが完了すること。

### Phase 3: 音質機能（EQ/クロスフェード）・外部連携・外部モジュール・MV
- **DSP & MV**:
  - 10バンド EQ、クロスフェード、16バンド FFT スペクトラムビジュアライザ、Linux 向け高音質デバイス/ALSA直結設定
  - ハイブリッド MV 再生（`media_kit` 統合と音声↔動画シームレス切替）
- **外部モジュール & サービス連携**:
  - `[NEW] rust/betterytm_core/src/sources/addon.rs`（`manifest.json` + `/search` + `/stream/{id}` 互換エンジン＆UI）
  - `[NEW] rust/betterytm_core/src/sync/`（Spotify プレイリスト大量インポート、Last.fm / ListenBrainz Scrobble）
  - `[NEW] rust/betterytm_core/src/desktop/discord.rs`（Linux Discord Rich Presence）
- **完了基準**: 外部ロスレスモジュールで FLAC/ALAC が再生・YTM フォールバックでき、EQ・MV切替・Scrobble・Discord RPC・Spotify取込が一通り動作すること。

### Phase 4: Automix（OSハイブリッド解析）& Listen Together & パッケージ配布完成
- **Automix**:
  - `[NEW] rust/betterytm_core/src/analysis/`（`BeatAnalyzer` トレイト、Linux Rust DSP/ML 実装）
  - `[NEW] ios/Runner/CoreMLBeatAnalyzer.swift`（Core ML モデルダウンロード＆Neural Engine 推論ブリッジ）
  - Rust DSP に `signalsmith-stretch` テンポ同期・ベースハンドオーバー・ボーカル衝突回避クロスフェード統合
- **Listen Together**:
  - `[NEW] rust/betterytm_core/src/sync/party.rs` & `[NEW] lib/features/party/`（`bitchord.v1` WebSocket クライアント＋NTP風クロック同期＋セルフホスト導線）
- **配布・CI 完成**:
  - `[NEW] packaging/arch/PKGBUILD`, `[NEW] packaging/appimage/`, `[NEW] .github/workflows/release.yml`
- **完了基準**: iOS と Linux の間で Listen Together の同期再生が成立し、Automix によるビート一致遷移が動作し、GitHub Actions から全ターゲット成果物が自動生成されること。

---

## 7. CI/CD & パッケージ配布設計（GitHub Actions + Arch Linux）

### 7.1 GitHub Actions ワークフロー

1. **継続的検証 (`ci.yml` - PR / main push)**:
   - `ubuntu-latest`: `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`（Rust コア単体テスト：TTML/LRCパーサー、バッチ翻訳分割、DSPミキサー、manifest解析、InnerTubeモック）+ `flutter analyze` + `flutter test`
2. **リリースビルド (`release.yml` - tag `v*` / manual dispatch)**:
   - **Job 1: iOS 未署名 `.ipa` (`macos-latest`)**:
     - `rustup target add aarch64-apple-ios` + `cmake` 準備
     - `flutter build ios --release --no-codesign`
     - `build/ios/iphoneos/Runner.app` を `Payload/` に格納して `zip` 化し、`BetterYTM-ios-unsigned.ipa` として Release / Artifact へアップロード
     - **実機適用方法**: 手元 Mac で Xcode 署名インストール、または **AltStore / SideStore / Sideloadly** で個人署名インストール（アップデート時は既存アプリを削除せず上書き署名してデータ保持）
   - **Job 2: Linux 汎用バンドル (`ubuntu-latest`)**:
     - `flutter build linux --release`
     - `BetterYTM-linux-x86_64.tar.gz`（ポータブルアーカイブ）
     - `BetterYTM-x86_64.AppImage`（`appimagetool` / `linuxdeploy` で gtk3・Rust `.so` 等をパッケージ化）
   - **Job 3: Arch Linux パッケージ (`ubuntu-latest` 上の `archlinux:base-devel` コンテナ)**:
     - コンテナ内でビルドおよび `makepkg -s --noconfirm` を実行し、`betterytm-<ver>-1-x86_64.pkg.tar.zst`（およびソース管理用 `PKGBUILD`）を成果物出力
     - `namcap` によるパッケージ lint（不足 `depends` や不正パス検証）を通過させる

### 7.2 Arch Linux `PKGBUILD` 設計ポイント
* `depends`: `gtk3`, `alsa-lib`, `pipewire` (or `pulse-native-provider`), `wpewebkit`, `libwpe`, `mpv`（MV用）
* `makedepends`: `rust`, `cargo`, `flutter`（または CI コンテナ内 SDK）, `cmake`, `clang`, `ninja`, `pkgconf`
* インストール先: `/usr/lib/betterytm/` 配下に Flutter バンドル + `libbetterytm_core.so` を配置し、`/usr/bin/betterytm` へシンボリックリンク、`/usr/share/applications/betterytm.desktop` とアイコン・ライセンス（GPL3）を正しく配置。

---

## 8. Verification Plan（検証計画）

計画承認後の各フェーズで実施する自動テストおよび実機手動検証項目です。

### 8.1 Automated Tests（自動テスト）
1. **Rust コア単体・統合テスト (`cargo test --workspace`)**:
   - **歌詞パーサー検証**: TTML（複線ボーカル・背景ボーカル・時間書式違い）、Enhanced LRC、通常 LRC、異常系 XML のパース精度テスト。
   - **翻訳バッチ検証**: 3,500 文字境界分割、間奏行スキップ、私有文字デリミタによる 1対1 復元、キャンセル時の即時中断テスト。
   - **Audio DSP 検証**: サイン波入力を用いたギャップレス連結のサンプル連続性検証、10バンド EQ ゲイン適用後のクリッピング/NaN 非発生検証、クロスフェード曲線検証。
   - **プロトコル検証**: `manifest.json` デシリアライズテスト、`bitchord.v1` メッセージパース & NTP `clockOffset` 計算テスト。
   - **モック InnerTube 検証**: サンプルレスポンス JSON からのトラック抽出およびプロバイダフォールバック順位テスト。
2. **Flutter 静的解析 & ウィジェットテスト**:
   - `flutter analyze`（警告ゼロ）
   - `flutter test`（レスポンシブ切替、歌詞スクロール・翻訳表示切替、プレイヤー状態遷移のウィジェットテスト）
3. **パッケージ検証（Arch Linux）**:
   - `makepkg --noconfirm` ビルド成功確認および `namcap *.pkg.tar.zst` でのエラーゼロ確認。

### 8.2 Manual Verification（実機手動検証）
1. **Arch Linux（CachyOS / Hyprland + Wayland / PipeWire）実機検証**:
   - Wayland 原生ウィンドウ表示、Apple Music 風すりガラス背景（Blur）の描画負荷・FPS 確認。
   - Google アカウント WebView ログインおよび Cookie 永続化・再起動後の同期確認。
   - MPRIS2（Waybar / `playerctl`）による再生・停止・曲送り・アートワーク表示確認。
   - Discord クライアント（通常版 / Flatpak版）への Rich Presence 表示確認。
   - `makepkg -si` でローカルインストールした状態での起動・アンインストール確認。
2. **iOS 実機サイドロード検証（Mac Xcode または AltStore / SideStore）**:
   - 未署名 `.ipa` の署名インストール、上書きアップデート時の SQLite データ・ダウンロード曲保持確認。
   - 画面ロック・バックグラウンド移行時の再生維持、コントロールセンター / ロック画面 / AirPods 操作の応答確認。
   - 電話着信・他アプリ音声割り込み後の一時停止・復帰確認。
   - Phase 4 にて Core ML ビート解析による Automix 遷移の聴感テスト、および iOS ↔ Linux 間での Listen Together 同期再生（ズレ 100ms 未満）の確認。
