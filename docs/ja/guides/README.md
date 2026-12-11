# ガイド

仕様（[specs/](../specs/README.md)）が cuno の振る舞いを決めるのに対し、ガイドは、目的ごとに仕様を読み直して、何をどう書くかを説明します。ガイドは新しいことを決めません。食い違えば仕様が正しいものです。

このページは利用者向けドキュメントの目次です。節とページを読む順に並べ、各ページが扱うことと、拠り所にする仕様を書きます。公開サイトのサイドバーもこの順に並べます。まだ書いていないページには、それを書く issue を添えます。

## はじめに

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [はじめに](getting-started.md) | cuno とは何か、インストール、最初のプログラムを作ってビルドし実行するまで | [concept.md](../concept.md)、[distribution.md](../specs/distribution.md#インストール方法)、[commands.md](../specs/commands.md#cuno-new-パス)、[project-layout.md](../specs/project-layout.md) |

## cuno を使う

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [ビルドと実行](build-and-run.md) | `cuno build` / `run` / `check` / `clean`、プロファイル、差分ビルド、出力先、複数の実行ファイル | [commands.md](../specs/commands.md#cuno-build--cuno-check)、[commands.md](../specs/commands.md#cuno-run)、[commands.md](../specs/commands.md#cuno-clean)、[build.md](../specs/build.md#プロファイル)、[build.md](../specs/build.md#差分ビルド並列ビルド)、[build.md](../specs/build.md#出力先ディレクトリ)、[manifest.md](../specs/manifest.md#bin)、[project-layout.md](../specs/project-layout.md) |
| [設定](configuration.md) | `Cuno.toml` の書き方、コンパイラ・OS・プロファイルごとの設定、`.cuno/config.toml` とユーザー単位の設定の重ね合わせ | [manifest.md](../specs/manifest.md#設定の重ね合わせ)、[manifest.md](../specs/manifest.md#2-階層の設定)、[manifest.md](../specs/manifest.md#プロジェクトの設定と信用)、[build.md](../specs/build.md#設定とフラグの対応) |
| [コンパイラとツールチェーン](compilers.md) | MSVC（cl）、Clang（clang / clang-cl）、GCC（MinGW-w64）の入れ方、場所とバージョンの指定、ほかのコンパイラと違うところ | [toolchain.md](../specs/toolchain.md)、[build.md](../specs/build.md#設定とフラグの対応)、[manifest.md](../specs/manifest.md#toolchain) |
| [テスト](testing.md) | テストの書き方、`cuno test` での実行と絞り込み、`[test]` の設定 | [testing.md](../specs/testing.md)、[commands.md](../specs/commands.md#cuno-test-絞り込み)、[manifest.md](../specs/manifest.md#test) |
| [整形と静的解析](fmt-and-lint.md) | `cuno fmt` と `cuno lint`、`[fmt]` と `[lint]` の設定、preset と allow / warn / deny | [dev-tools.md](../specs/dev-tools.md)、[commands.md](../specs/commands.md#cuno-fmt) |
| [依存ライブラリとレシピ](dependencies.md) | `[dependencies]` の書き方、Git / URL / パスの依存、レシピで使う既存ライブラリ、features、システムライブラリ、`Cuno.lock`、`cuno add` / `remove` / `update` / `tree` | [dependencies.md](../specs/dependencies.md)、[commands.md](../specs/commands.md#cuno-add)、[commands.md](../specs/commands.md#cuno-remove-名前)、[commands.md](../specs/commands.md#cuno-update-名前)、[commands.md](../specs/commands.md#cuno-tree) |
| [ライブラリを作る](libraries.md) | `cuno new --lib`、`[lib]`、静的ライブラリと共有ライブラリ、ほかのパッケージからのリンク | [manifest.md](../specs/manifest.md#lib)、[commands.md](../specs/commands.md#--lib-で生成するもの)、[project-layout.md](../specs/project-layout.md#ライブラリ)、[build.md](../specs/build.md#ライブラリの作成)、[dependencies.md](../specs/dependencies.md#リンク方式) |
| [カスタムビルドルール](custom-rules.md) | ソースから別のファイルを作る処理（コード生成やシェーダーなど）を `Cuno.toml` に書く | [build.md](../specs/build.md#カスタムビルド処理3-層構造)、[build.md](../specs/build.md#カスタムルール) |
| [ワークスペース](workspaces.md) | 複数のパッケージを 1 つにまとめる `[workspace]`、コマンドの対象と `-p`、共有するもの、受け継ぐ設定と依存 | [manifest.md](../specs/manifest.md#ワークスペースworkspace)、[commands.md](../specs/commands.md#cuno-build--cuno-check) |
| [vendor](vendoring.md) | 依存をリポジトリに置く `cuno vendor`、ネットワークなしでのビルド、`cuno fetch` | [dependencies.md](../specs/dependencies.md#vendor依存をリポジトリに置く)、[commands.md](../specs/commands.md#cuno-vendor)、[commands.md](../specs/commands.md#cuno-fetch) |

## ほかのツールから移る

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [ほかのツールからの移行](migration.md) | CMake、Visual Studio、ctest、clang-format などでしていたことを、cuno でどうするか | 各仕様 |

## ゲーム開発

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [ゲーム開発向けの設定](game-development.md) | 例外と RTTI を切る、C ランタイムを取り込むなど、ゲームでよく選ぶ設定と、選んだときにできなくなること | [build.md](../specs/build.md#設定とフラグの対応)、[manifest.md](../specs/manifest.md#build) |

## リファレンス

- [コマンド](../specs/commands.md): すべてのコマンドとオプション、出力、終了コード。
- [仕様](../specs/README.md): 仕様をそのまま載せます。ガイドはここを拠り所にします。

## プロジェクト

- [cuno とは](../concept.md): cuno が何のためにあるか。
- [ロードマップ](../roadmap.md): マイルストーンと、それぞれで作るもの。

## 予定

- OS とカーネル、組み込みの開発のガイド: 予定（時期未定、#366）。cuno が freestanding のビルドに対応してから書きます（[roadmap.md](../roadmap.md#将来の検討事項)）。

## ページの書き方

ガイドの各ページは、次の形で書きます。

1. **冒頭の 1 文**: このページを読むと何ができるようになるか。
2. **手順と例**: 何をどう書き、何を実行するか。`Cuno.toml` の例と、コマンドとその出力を載せます。
3. **仕様へのリンク**: 振る舞いを述べる文ごとに、それを決めている仕様の節へリンクします。ページは振る舞いを決めません。ページと仕様が食い違えば、仕様が正しいものです。このことはこの目次の冒頭で一度言っているので、各ページの冒頭で繰り返しません。
4. **「予定」の節**: ページの最後に置きます。まだ作っていない機能を、マイルストーンと issue へのリンクを添えて並べます（例: `予定（M10、#535）`）。まだ作っていない機能を、本文で使えるかのように書きません。その issue が閉じたら、本文へ移して「予定」から消します。
