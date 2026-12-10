---
layout: home
hero:
  name: cuno
  text: C/C++ のビルドを 1 つのファイルで
  tagline: ビルド・実行・テスト・整形・静的解析を、1 つの Cuno.toml から。MSVC、Clang、GCC で。
  actions:
    - theme: brand
      text: ガイドを読む
      link: /ja/guides/README
    - theme: alt
      text: GitHub
      link: https://github.com/itsakeyfut/cuno
features:
  - title: 1 つの設定ファイル
    details: Cuno.toml に書いた設定が、どのコンパイラのフラグにもなります。コンパイラごと、OS ごと、プロファイルごとに上書きできます。
  - title: コンパイラを選ばない
    details: MSVC（cl）、Clang（clang / clang-cl）、GCC を見つけて使います。Windows では Visual Studio の環境を自動で整えます。
  - title: テストも整形も同じコマンドで
    details: cuno test、cuno fmt、cuno lint。テスト用のヘッダは cuno に付いていて、取ってくるものはありません。
  - title: 依存ライブラリ
    details: Git、URL、パスの依存と、レシピで使う既存のライブラリ。取得したものは Cuno.lock に記録し、次のビルドも同じものを使います。
---

# cuno ドキュメント

## インストール

Windows（PowerShell）:

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

Linux・macOS:

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

ほかの入れ方は [distribution.md](specs/distribution.md#インストール方法) にあります。

## 目次

- ### ガイド
    - [ガイドについて](guides/README.md)
    - [はじめに](guides/getting-started.md)
    - [ビルドと実行](guides/build-and-run.md)
    - [設定](guides/configuration.md)
    - [コンパイラとツールチェーン](guides/compilers.md)
    - [テスト](guides/testing.md)
    - [整形と静的解析](guides/fmt-and-lint.md)
    - [依存ライブラリとレシピ](guides/dependencies.md)
    - [ほかのツールからの移行](guides/migration.md)
    - [ゲーム開発向けの設定](guides/game-development.md)
- ### リファレンス
    - [コマンド](specs/commands.md)
    - [仕様の読み方](specs/README.md)
    - [概要](specs/overview.md)
    - [プロジェクト構成](specs/project-layout.md)
    - [設定ファイル](specs/manifest.md)
    - [ツールチェーン](specs/toolchain.md)
    - [ビルド](specs/build.md)
    - [依存ライブラリ](specs/dependencies.md)
    - [テスト](specs/testing.md)
    - [開発ツール](specs/dev-tools.md)
    - [配布](specs/distribution.md)
    - [内部構成](specs/architecture.md)
- ### プロジェクト
    - [cuno とは](concept.md)
    - [ロードマップ](roadmap.md)
