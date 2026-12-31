# ガイド

cuno で「これをしたい」と思ったときに、何を書いて何を実行すればいいかを、目的ごとに案内します。はじめてなら、下の表の「はじめに」から読んでください。CMake や Visual Studio から移ってきたなら、「ほかのツールからの移行」が近道です。

ガイドは、仕様（[specs/](../specs/README.md)）を目的ごとに読み直したもので、新しいことは決めません。食い違っていたら、仕様が正しいものです。

このページは利用者向けドキュメントの目次です。読む順に並べてあり、公開サイトのサイドバーも同じ順です。各ページが扱うことと、拠り所にする仕様を添えています。まだ書いていないページには、それを書く issue を添えます。

## はじめに

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [はじめに](getting-started.md) | cuno とは何か、インストール、最初のプログラムを作ってビルドし実行するまで | [コンセプト](../concept.md)、[配布の仕様](../specs/distribution.md#インストール方法)、[コマンドの仕様](../specs/commands.md#cuno-new-パス)、[プロジェクト構成の仕様](../specs/project-layout.md) |

## cuno を使う

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [ビルドと実行](build-and-run.md) | `cuno build` / `run` / `check` / `clean`、プロファイル、差分ビルド、出力先、複数の実行ファイル | [コマンドの仕様](../specs/commands.md#cuno-build--cuno-check)、[コマンドの仕様](../specs/commands.md#cuno-run)、[コマンドの仕様](../specs/commands.md#cuno-clean)、[ビルドの仕様](../specs/build.md#プロファイル)、[ビルドの仕様](../specs/build.md#差分ビルド並列ビルド)、[ビルドの仕様](../specs/build.md#出力先ディレクトリ)、[設定ファイルの仕様](../specs/manifest.md#bin)、[プロジェクト構成の仕様](../specs/project-layout.md) |
| [ビルドエンジン](build-engine.md) | cuno のビルドエンジンと Ninja の違い、Ninja が見逃して cuno が気づくケース、cuno が見逃すケース、Ninja と比べた速さ | [ビルドの仕様](../specs/build.md#ビルドエンジン)、[ビルドの仕様](../specs/build.md#変更の判定) |
| [設定](configuration.md) | `Cuno.toml` の書き方、コンパイラ・OS・プロファイルごとの設定、`.cuno/config.toml` とユーザー単位の設定の重ね合わせ | [設定ファイルの仕様](../specs/manifest.md#設定の重ね合わせ)、[設定ファイルの仕様](../specs/manifest.md#2-階層の設定)、[設定ファイルの仕様](../specs/manifest.md#プロジェクトの設定と信用)、[ビルドの仕様](../specs/build.md#設定とフラグの対応) |
| [コンパイラとツールチェーン](compilers.md) | MSVC（cl）、Clang（clang / clang-cl）、GCC（MinGW-w64）の入れ方、場所とバージョンの指定、ほかのコンパイラと違うところ | [ツールチェーンの仕様](../specs/toolchain.md)、[ビルドの仕様](../specs/build.md#設定とフラグの対応)、[設定ファイルの仕様](../specs/manifest.md#toolchain) |
| [テスト](testing.md) | cuno のテストを作った理由と特徴、テストの書き方、`cuno test` での実行と時間制限、サニタイザ、カバレッジ、JUnit、`cuno bench`、GoogleTest・Catch2・doctest の実行 | [テストの仕様](../specs/testing.md)、[ビルドの仕様](../specs/build.md#サニタイザ)、[依存ライブラリの仕様](../specs/dependencies.md#ビルド)、[コマンドの仕様](../specs/commands.md#cuno-bench-絞り込み)、[コマンドの仕様](../specs/commands.md#cuno-test-絞り込み)、[設定ファイルの仕様](../specs/manifest.md#test) |
| [整形と静的解析](fmt-and-lint.md) | `cuno fmt` と `cuno lint`、`[fmt]` と `[lint]` の設定、preset と allow / warn / deny、名前の付いたコーディングルール | [開発ツールの仕様](../specs/dev-tools.md)、[コマンドの仕様](../specs/commands.md#cuno-fmt) |
| [安全のための検査](safety.md) | コンパイラの警告、サニタイザ、静的解析、テストとカバレッジが、それぞれ何を捕まえて何を捕まえないか、CI で動かすコマンド | [ビルドの仕様](../specs/build.md#サニタイザ)、[テストの仕様](../specs/testing.md#サニタイザ)、[開発ツールの仕様](../specs/dev-tools.md#lint)、[コマンドの仕様](../specs/commands.md#終了コード) |
| [依存ライブラリとレシピ](dependencies.md) | `[dependencies]` の書き方、Git / URL / パスの依存、レシピで使う既存ライブラリ、features、システムライブラリ、`Cuno.lock`、`cuno add` / `remove` / `update` / `tree` | [依存ライブラリの仕様](../specs/dependencies.md)、[コマンドの仕様](../specs/commands.md#cuno-add)、[コマンドの仕様](../specs/commands.md#cuno-remove-名前)、[コマンドの仕様](../specs/commands.md#cuno-update-名前)、[コマンドの仕様](../specs/commands.md#cuno-tree) |
| [レシピ一覧](recipes.md) | レシピがあるライブラリ、cuno が確かめたバージョン、ライセンス、features、使い方の例 | [依存ライブラリの仕様](../specs/dependencies.md#インデックスとレシピ) |
| [ライブラリを作る](libraries.md) | `cuno new --lib`、`[lib]`、静的ライブラリと共有ライブラリ、ほかのパッケージからのリンク | [設定ファイルの仕様](../specs/manifest.md#lib)、[コマンドの仕様](../specs/commands.md#--lib-で生成するもの)、[プロジェクト構成の仕様](../specs/project-layout.md#ライブラリ)、[ビルドの仕様](../specs/build.md#ライブラリの作成)、[依存ライブラリの仕様](../specs/dependencies.md#リンク方式) |
| [カスタムビルドルール](custom-rules.md) | ソースから別のファイルを作る処理（コード生成やシェーダーなど）を `Cuno.toml` に書く | [ビルドの仕様](../specs/build.md#カスタムビルド処理3-層構造)、[ビルドの仕様](../specs/build.md#カスタムルール) |
| [ワークスペース](workspaces.md) | 複数のパッケージを 1 つにまとめる `[workspace]`、コマンドの対象と `-p`、共有するもの、受け継ぐ設定と依存 | [設定ファイルの仕様](../specs/manifest.md#ワークスペースworkspace)、[コマンドの仕様](../specs/commands.md#cuno-build--cuno-check) |
| [vendor](vendoring.md) | 依存をリポジトリに置く `cuno vendor`、ネットワークなしでのビルド、`cuno fetch` | [依存ライブラリの仕様](../specs/dependencies.md#vendor依存をリポジトリに置く)、[コマンドの仕様](../specs/commands.md#cuno-vendor)、[コマンドの仕様](../specs/commands.md#cuno-fetch) |

## ほかのツールから移る

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [ほかのツールからの移行](migration.md) | CMake、Visual Studio、ctest、clang-format などでしていたことを、cuno でどうするか | 各仕様 |

## ゲーム開発

| ページ | 扱うこと | 拠り所の仕様 |
|---|---|---|
| [ゲーム開発向けの設定](game-development.md) | 例外と RTTI を切る、C ランタイムを取り込むなど、ゲームでよく選ぶ設定と、選んだときにできなくなること | [ビルドの仕様](../specs/build.md#設定とフラグの対応)、[設定ファイルの仕様](../specs/manifest.md#build) |

## リファレンス

- [コマンド](../specs/commands.md): すべてのコマンドとオプション、出力、終了コード。
- [仕様](../specs/README.md): 仕様をそのまま載せます。ガイドはここを拠り所にします。

## プロジェクト

- [cuno とは](../concept.md): cuno が何のためにあるか。
- [ロードマップ](../roadmap.md): マイルストーンと、それぞれで作るもの。

## 予定

- OS とカーネル、組み込みの開発のガイド: 予定（M16、#366）。cuno が freestanding のビルドに対応してから書きます（[ロードマップ](../roadmap.md#m16-os組み込み開発)）。

## ページの書き方

ガイドの各ページは、次の形で書きます。

1. **冒頭の 1 文**: このページを読むと何ができるようになるか。
2. **手順と例**: 何をどう書き、何を実行するか。`Cuno.toml` の例と、コマンドとその出力を載せます。
3. **仕様へのリンク**: 振る舞いを述べる文ごとに、それを決めている仕様の節へリンクします。ページは振る舞いを決めません。ページと仕様が食い違えば、仕様が正しいものです。このことはこの目次の冒頭で一度言っているので、各ページの冒頭で繰り返しません。
4. **「予定」の節**: ページの最後に置きます。まだ作っていない機能を、マイルストーンと issue へのリンクを添えて並べます（例: `予定（M<n>、#<issue>）`）。まだ作っていない機能を、本文で使えるかのように書きません。その issue が閉じたら、本文へ移して「予定」から消します。
