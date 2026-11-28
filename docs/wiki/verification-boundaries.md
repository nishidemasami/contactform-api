# 形式手法検証の適用境界とテスト使い分けガイド

> 最終更新: 2026-11-28 | ソース: raw/00000011_形式手法による検証.md, コードベース全 `*.rs` の実装棚卸し

本リポジトリにおいて「なぜ `cargo test` だけでテストしている `*.rs` があるのか」の理由と、**Verus で検証できなくなる目安**・**Kani でも検証できなくなる目安**を実務判断用に整理したナレッジページ。

---

## 1. なぜ `cargo test` だけでテストしている `*.rs` があるのか

本リポジトリは **Verified Core 分離方式（Functional Core, Imperative Shell）** を採用しており、すべての `*.rs` に形式手法を適用するのではなく、以下の理由から意図的に `cargo test`（および結合テスト）へ委ねているファイルがある。

1. **外部 I/O・OS・巨大クレートの殻（Imperative Shell）であり、形式モデルに乗らないため**
   - 実 DB（PostgreSQL / Aurora DSQL）、AWS Lambda ランタイム、環境変数（`std::env`）、ログ出力（`tracing`）、非同期ランタイム（`tokio`）、JSON パーサ（`serde_json`）、ORM（`sea-orm`）は OS や外部サービス・FFI・巨大マクロに依存しており、Verus / Kani が前提とする「閉じた決定論的関数」としてそのまま検証できない。
2. **発見したいバグの種類が形式手法では検出できないため**
   - 例えば [`seaorm_inquiry_repository.rs`](../../core/infrastructure/src/repository/inquiry/seaorm_inquiry_repository.rs) で検証したい本質は「実 PostgreSQL の `insertonly` ロールで `RETURNING` なし `INSERT` が通るか」「一意制約違反が本当に `SqlErr::UniqueConstraintViolation` として返り `Duplicate` に変換されるか」であり、モック上で数学的証明をしても実 DB の SQL 構文・ロール権限・エラーコード不整合は検出できない。
3. **純粋判定ロジックはすでに Verified Core へ切り出し済みで、外側は薄い接着コードだから**
   - 例えば [`router.rs`](../../core/presentation/src/lambda/router.rs) は `ApiGatewayV2httpRequest` から `method` と `path` を抜き出して [`http_decision.rs`](../../core/presentation/src/lambda/http_decision.rs) に渡すだけの薄いアダプタである。ルーティング規則の本丸は `http_decision.rs` で Verus + Kani 検証済みのため、`router.rs` 側は AWS イベント構造体との配線だけを `cargo test` で確認する方が費用対効果（ROI）が高い。
4. **型定義・トレイト定義・マクロ生成のみで独自ロジックを持たないため**
   - DTO・エラー `enum`・リポジトリ `trait`・`mod.rs` / `lib.rs`・SeaORM エンティティ・OpenAPI スキーマ定義などは、分岐ロジック自体がないか上位レイヤーのテスト・Kani で間接的に検証されている。

---

## 2. リポジトリ内 `*.rs` の検証レイヤー別マッピング

| 検証レイヤー | 対象ファイル（代表例） | このレイヤーに置いている理由 |
|---|---|---|
| **Verus + Kani**（＋必要に応じ `cargo test`） | `core/domain/src/inquiry/validation.rs`<br>`core/presentation/src/lambda/http_decision.rs` | `no_std`・`alloc` 非依存・外部クレートゼロの純粋コア（Verified Core）。任意長入力への完全契約を Verus（`--no-cheating`）で証明し、標準ライブラリとの同値性を Kani で橋渡ししている。 |
| **Kani + `cargo test`**（Verus 対象外） | `core/domain/src/inquiry/value_object.rs`<br>`core/domain/src/inquiry/entity.rs`<br>`core/application/src/inquiry/create.rs` | `alloc::String`・`Uuid`・`chrono::DateTime`・`impl Into<String>`・`Arc<dyn InquiryRepository>`・`async fn` を扱うため Verus 単体検証の枠外。非決定要素（`Uuid::now_v7` / `Utc::now`）を分離した `execute_with_metadata` 等を Kani で網羅検証し、非決定的入口や具体例は `cargo test` で確認している。 |
| **`cargo test` のみ**（Verus / Kani ともに対象外） | `api/lambda/src/main.rs`<br>`core/infrastructure/src/repository/inquiry/seaorm_inquiry_repository.rs`<br>`core/presentation/src/lambda/router.rs` | `tokio` / `lambda_runtime` / `std::env` / `OnceCell` / `sea-orm` / `serde_json` / `aws_lambda_events` に依存する外部境界・実 DB 結合・薄い配線コードのため。 |
| **上位テスト・結合テストで間接検証**（ファイル内にテストなし） | `core/presentation/src/lambda/inquiry_handler.rs`, `lambda_executor.rs`<br>`core/infrastructure/src/db/*.rs`<br>`core/presentation/src/api/*.rs`, `api/lambda/src/bin/export_openapi.rs`<br>各種 `dto.rs` / `*_error.rs` / `repository.rs` / `inquiries.rs` / `mod.rs` / `lib.rs` | ハンドラや DB 接続層は `main.rs` のテストや `sam local` + `pytest` 結合テストで統合確認。DTO・エラー型・OpenAPI 定義・エンティティはデータ定義やマクロ主体で独立した検証ロジックを持たない。 |

---

## 3. Verus で検証できなくなる（／一気に厳しくなる）目安

本プロジェクトの運用（`verus --crate-type=lib --no-cheating` によるスタンドアロン Verified Core 検証）および Verus 一般の制約に基づく目安。

### 依存・環境面
- **外部クレートを使い始めたとき**: `uuid`, `chrono`, `serde`, `http`, `aws_lambda_events`, `sea-orm`, `tokio` などの外部型を引数・戻り値・内部実装に持ち込むと、`--no-cheating` 環境では仕様を仮定（`external_body` / `assume_specification`）できず通らない。
- **`std` の副作用・OS 機能に触れたとき**: 環境変数、ファイル・ネットワーク I/O、現在時刻（`Utc::now`）、乱数（`Uuid::now_v7`）、スレッド、ログ出力（`tracing`）など、入力だけで出力が一意に決まらない処理。
- **重い依存クレートを含むパッケージ全体を対象にしようとしたとき**: プロジェクトの Rust ツールチェーン固定バージョンや `no_std` 構成と `vstd` の依存が衝突しやすい。

### 言語機能・データ構造面
- **ヒープ確保（`alloc`）や高度な標準ライブラリ API をそのまま使うとき**: `String` / `Vec` の動的確保・結合、`impl Into<String>`、`str::trim()` やイテレータチェーン（`.chars().count()` 等）は、スタンドアロン Verus では直接扱えず、`&[u8]` の手動インデックス走査へ落とす必要が出る。
- **`async fn` / `Future` / `#[async_trait]` を使うとき**: 非同期ステートマシンは Verus の直接検証対象外。
- **動的ディスパッチ（`dyn Trait`）や複雑なジェネリクス・クロージャを使うとき**: `Arc<dyn InquiryRepository>` のようなトレイトオブジェクト経由の呼び出しは演繹証明と相性が悪い。
- **`unsafe`・FFI・複雑な手続きマクロを使うとき**: `#[derive(Serialize, Deserialize, ToSchema)]` や C ライブラリ呼び出し。

### アルゴリズム・証明コスト面
- **ループ不変条件（`invariant`）や停止性測度（`decreases`）を綺麗に書けないとき**: JSON パーサのような複雑な再帰構文解析や、状態が絡み合う手続きコード。
- **SMT ソルバ（Z3）が苦手な演算が中心のとき**: 浮動小数点演算、非線形整数算術（64bit 除算・剰余の連鎖）、複雑なビット並列演算、暗号処理（rlimit 超過・タイムアウトになりやすい）。

> **Verus 維持のクイック目安**: 「外部クレートなし・`core` のみ・`&[u8]` やプリミティブと単純な `enum`/`struct` だけで完結する純粋関数」に落とせるなら Verus 向き。`String`・`Uuid`・`DateTime`・`async`・`dyn Trait` をまたぎ始めたら **Kani へ切り替える**。

---

## 4. Kani でも検証できなくなる（／実用にならなくなる）目安

Kani（CBMC による有界モデル検査）は `alloc`・`Uuid`・`chrono`・`dyn Trait`・決定的 `async fn` まで踏み込めるが、以下のラインを超えるとエラーまたは実用不能なタイムアウトになる。

### 技術的に検証不能になるライン
- **OS システムコール・外部 I/O・非決定的入力に到達するとき**: DB 通信（PostgreSQL / Aurora DSQL）、HTTP/TLS 通信、AWS SDK 呼び出し、ファイル I/O、環境変数（`std::env`）、システムクロック（`Utc::now`）、OS 乱数（`Uuid::now_v7`）。
- **未対応の FFI（C ライブラリ）やインラインアセンブリが依存グラフに入るとき**: 暗号ライブラリ（`aws-lc-rs`, `ring` 等）や DB ドライバを含むクレート全体に `cargo kani -p` をかけるとビルド・検証が失敗または極端に重くなる（対策：純粋モジュールを分離しスタンドアロン `kani <file.rs>` で検証する）。
- **非同期ランタイム・マルチスレッド・OS ロックを動かすとき**: `tokio` ランタイム（epoll・スケジューラ・タイマー）、`std::thread`、`Mutex` / `OnceCell` など（※I/O を待たない決定的 `async fn` だけは `Waker::noop()` + `AtomicUsize` で回避可能）。

### 状態爆発（SAT ソルバのタイムアウト・メモリ枯渇）を起こすライン
- **入力サイズやループ上限（`#[kani::unwind(N)]`）が大きい・非有界なとき**: 数バイト〜十数バイト程度なら高速だが、数十〜数百回以上ループする汎用パーサや長大文字列の全探索は論理式が指数関数的に膨張する。
- **標準ライブラリの重い最適化コードを通るとき**:
  - シンボリック配列への `core::str::from_utf8`（チャンク検証ループ）
  - シンボリック文字列への `str::trim()`（双方向 `DoubleEndedSearcher`）
  - シンボリック文字列への `str::chars().count()`（SWAR ビット並列最適化）
  - `Uuid` 同士の直接 `assert_eq!`（16 バイト `memcmp` ループによる unwind 超過）
- **文字列フォーマット・汎用シリアライザ・正規表現を通るとき**: `serde_json` のパース／シリアライズ、`format!` / `Display` / `tracing` マクロの展開は分岐とヒープ操作が膨大になりハングしやすい。
- **64bit 整数除算・剰余や暗号計算を含むとき**: `chrono::Utc.timestamp_opt` の暦計算（閏年・年月日算出）やハッシュ計算は SAT ソルバ負荷が極めて高い。
- **ループ内や分岐ごとにヒープ確保（`malloc` / `realloc`）を繰り返すとき**: `String::push` / `Vec::push` のループや `match` 各分岐での `String::from` 重複は、CBMC の単一 SSA 論理式上でヒープオブジェクト数を倍増させる。

### 工学的・ROI 面で Kani を使わないライン
- **検証対象の本質が「外部システムとの実結合仕様」のとき**: SQL 構文の正しさ、DB ロール権限（`RETURNING` 禁止等）、DB エラーコードのマッピング、API Gateway からの実イベント形式は、実環境に近い `cargo test` や `sam local` + `pytest` でないと意味がない。
- **すでに Verified Core にロジックを委譲済みの薄い配線コードのとき**: 変換や呼び出しだけのコードに Kani ハーネスを書くコストに対して、新たに防げるバグがほぼない。

---

## 5. 新規コード追加時のクイック判断フロー

新しく `.rs` ファイルや関数を追加するときは、上から順に当てはめて検証手法を決める。

1. **実 DB・AWS・環境変数・`tokio`・`serde_json`・`sea-orm`・`lambda_runtime` に触るか？**
   - **Yes** → **`cargo test`（＋結合テスト）** を基本とする。
   - ただし、その中に「セキュリティ上重要／境界値ミスが起きやすい純粋判定ロジック」が混ざっている場合は、その部分だけを `no_std` モジュールへ切り出して手順 2 へ進める（例：`router.rs` → `http_decision.rs`）。
2. **`alloc`（`String` / `Vec`）・外部値型（`Uuid` / `DateTime`）・`dyn Trait`・決定的 `async fn` を使うか？**
   - **No**（`core` のみ・`&[u8]` や単純型で完結し、任意長入力や境界バグを防ぎたい）
     → **Verus（`--no-cheating`）＋ Kani（標準ライブラリとの同値性確認）**
   - **Yes**（かつ入力を小さい固定長に制限でき、I/O なし・`Waker::noop()` 等で決定論的に実行できる）
     → **Kani ＋ `cargo test`**
   - **Yes**（だが `serde_json`・`format!`・重い依存クレートが絡み状態爆発する）
     → **`cargo test`**（判定ロジックだけ切り出せるならスタンドアロン `kani <file.rs>` を検討）

---

## 関連ページ

- [coding-conventions.md](./coding-conventions.md) — Rust コーディング規約・形式手法の実装ノウハウ詳細
- [known-issues.md](./known-issues.md) — Verus / Kani のツールチェーン制約と状態爆発の既知問題
- [cicd.md](./cicd.md) — GitHub Actions での Verus / Kani / `cargo test` / 結合テスト実行構成
- [overview.md](./overview.md) — プロジェクト全体概要・アーキテクチャ
