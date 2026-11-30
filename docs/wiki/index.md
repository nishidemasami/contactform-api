# ウィキ インデックス

> 最終更新: 2026-11-28

`contactform-api` プロジェクトのウィキ全ページ一覧。

---

## スキーマ・ナビゲーション

| ページ | 概要 | 最終更新 |
|---|---|---|
| [llm-wiki.md](./llm-wiki.md) | LLM-WIKI運用ルール（スキーマ定義） | 2026-08-16 |
| [index.md](./index.md) | このファイル（ウィキ目次） | 2026-11-28 |
| [log.md](./log.md) | 操作ログ（append-only）| 2026-11-28 |

## プロジェクト概要・要件

| ページ | 概要 | 最終更新 |
|---|---|---|
| [overview.md](./overview.md) | プロジェクト全体概要・アーキテクチャ | 2026-11-27 |
| [requirements.md](./requirements.md) | 要件定義 | 2026-11-27 |

## 開発規約

| ページ | 概要 | 最終更新 |
|---|---|---|
| [coding-conventions.md](./coding-conventions.md) | コーディング規約（Rust・クリーンアーキテクチャ・DDD・`no_std`・形式手法検証）| 2026-11-28 |
| [verification-boundaries.md](./verification-boundaries.md) | 形式手法検証（Verus / Kani）と `cargo test` の適用境界・使い分けガイド | 2026-11-28 |
| [api.md](./api.md) | API規約（Lambda最適化・DBアクセス制限・バリデーション仕様）| 2026-11-28 |
| [infrastructure.md](./infrastructure.md) | インフラ規約（AWS SAM・サーバレス構成）| 2026-08-16 |
| [database.md](./database.md) | DB規約（Liquibase・Aurora DSQL・SeaORM）| 2026-11-27 |
| [frontend.md](./frontend.md) | フロントエンド規約（Next.js・TypeScript）| 2026-11-28 |
| [cicd.md](./cicd.md) | CI/CD規約（GitHub Actions・形式手法CI検証）| 2026-11-27 |
| [review-process.md](./review-process.md) | レビュープロセス・PR運用規約 | 2026-08-16 |

## 設定・運用

| ページ | 概要 | 最終更新 |
|---|---|---|
| [github-settings.md](./github-settings.md) | GitHubリポジトリ設定 | 2026-08-16 |
| [aws-settings.md](./aws-settings.md) | AWS設定・OIDC・SSMパラメータ体系 | 2026-08-16 |
| [retained.md](./retained.md) | retainedサブシステム（永続S3インフラ） | 2026-08-16 |

## 問題・バックログ

| ページ | 概要 | 最終更新 |
|---|---|---|
| [known-issues.md](./known-issues.md) | 既知の問題・制約事項 | 2026-11-27 |
| [backlog.md](./backlog.md) | バックログ・懸念事項・TODO | 2026-11-27 |

---

## ソース対応表

| `docs/raw/` ファイル | 対応するウィキページ |
|---|---|
| `20260816_要件.md` | overview.md, requirements.md, aws-settings.md, coding-conventions.md |
| `00000001_コーディング規約と実装例.md` | coding-conventions.md |
| `00000002_API規約と実装例.md` | api.md |
| `00000003_インフラ規約と実装例.md` | infrastructure.md, aws-settings.md |
| `00000004_レビュー規約.md` | review-process.md, cicd.md |
| `00000005_GitHub設定.md` | github-settings.md, overview.md |
| `00000006_DB規約と実装例.md` | database.md, cicd.md |
| `00000007_CICD規約と実装例.md` | cicd.md |
| `00000008_AWS規約と実装例.md` | aws-settings.md |
| `00000009_フロントエンド規約と実装例.md` | frontend.md, cicd.md, infrastructure.md |
| `00000010_既知の問題.md` | known-issues.md |
| `00000011_形式手法による検証.md` | coding-conventions.md, cicd.md, known-issues.md, backlog.md, overview.md |
| `BACKLOG.md` | backlog.md |
