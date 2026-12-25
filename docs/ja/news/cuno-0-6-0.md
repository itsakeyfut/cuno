# cuno 0.6.0

*2026-12-15 · リリース*

![cuno 0.6.0](../../../assets/news/thumbnail.svg)

エンジンとゲームとエディタを、1 つのコマンドでまとめてビルドしたくありませんか？ そして、そのプログラムを Visual Studio のデバッガで止めて、中を覗きたくありませんか？ 0.6.0 で、どちらもできるようになりました！

0.6.0 は、毎日の開発を快適にするためのリリースです。複数のパッケージをまとめる**ワークスペース**、Visual Studio と VS Code との**連携**、大きなプロジェクトのための**ビルドの高速化**、そして設定をもっと楽に書くための仕組みが加わりました。

## ワークスペース

ゲームが大きくなると、エンジン、ゲーム本体、エディタのように、パッケージを分けたくなります。ワークスペースのルートに `Cuno.toml` を 1 つ置けば、それらをまとめて扱えます。

```toml
[workspace]
members = ["engine", "game", "editor"]

[workspace.package]          # メンバーが受け継げる値
version = "0.3.0"
cxx-std = "c++20"

[workspace.dependencies]     # メンバーが名前で使える依存
sdl3 = "3.4"

[workspace.build]            # すべてのメンバーに効く設定
warnings-as-errors = true
```

ルートで `cuno build` すれば、メンバーがまとめてビルドされます。

```sh
cuno build
```

<video src="../../../assets/news/cuno-0-6-0/workspace.webm" autoplay loop muted playsinline></video>

`Cuno.lock` も `compile_commands.json` もワークスペースに 1 つです。`cuno fmt` と `cuno lint` もまとめてかかります。メンバーの中でコマンドを動かしても、ワークスペースの `Cuno.lock` を使います。

## Visual Studio と VS Code で

`cuno ide vs` で、Visual Studio のソリューションを書き出せます。

```sh
cuno ide vs
```

<video src="../../../assets/news/cuno-0-6-0/ide-vs.webm" autoplay loop muted playsinline></video>

ソリューションのプロジェクトは cuno でビルドし、そのまま Visual Studio のデバッガで、ブレークポイントを置いて止められます。VS Code なら、`cuno ide vscode` でタスクと起動の設定を書き出します。

エディタやほかのツールのために、`cuno metadata` はプロジェクトの中身（パッケージ、ターゲット、出力先、コンパイラ）を JSON で出力します。

```sh
cuno metadata
```

<video src="../../../assets/news/cuno-0-6-0/metadata.webm" autoplay loop muted playsinline></video>

## 大きなプロジェクトを速く

ソースが増えてきたら、プリコンパイルヘッダとユニティビルドを使えます。

```toml
[build]
precompiled-header = "src/pch.h"
unity = true
```

プリコンパイルヘッダは、cuno がそのヘッダをすべてのソースの先頭に含めるので、ソースに `#include "pch.h"` を書く必要はありません。MSVC、clang、GCC のどれでも、同じ書き方で使えます。ユニティビルドは、ソースを 8 個ずつ 1 つにまとめてコンパイルします。どちらも、使うと決めたときだけ効きます。

## 設定をもっと楽に

- **独自のプロファイル**：`dev` と `release` のほかに、プロファイルを作れます。

  ```toml
  [profile.profiling]
  inherits = "release"
  debug-info = true
  ```

- **`[alias]`**：よく使うコマンドに別名を付けられます。

  ```toml
  [alias]
  b = "build"
  rr = "run --release"
  ```

- **`[base]`**：複数のリポジトリで、`[fmt]`、`[lint]`、`[build]` の土台を共有できます。Git から取ってきた土台は、`Cuno.lock` に固定されます。

  ```toml
  [base]
  git = "https://example.com/company/cuno-base.git"
  tag = "v3"
  ```

- **`cuno init`** は、手で書いた `.clang-format` と `.clang-tidy` を `Cuno.toml` に取り込みます。

## レシピインデックスに 4 つのライブラリ

レシピインデックスに、**Dear ImGui**、**nlohmann/json**、**spdlog**、**tinygltf** が加わりました。CMake を持たないライブラリも、ソースの一覧からビルドするレシピで扱えるようになりました。

たとえば nlohmann/json を足して、ゲームの設定を JSON で読むなら、こうです。

```sh
cuno add nlohmann_json
```

```cpp
#include <cstdio>
#include <nlohmann/json.hpp>

int main() {
    auto settings = nlohmann::json::parse(R"({"width": 1280, "height": 720, "vsync": true})");
    std::printf("%s\n", settings.dump(2).c_str());
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-6-0/json.webm" autoplay loop muted playsinline></video>

## そのほかの変更

- Windows では、リンクとアーカイブの引数をレスポンスファイルで渡します。大きなプログラムが、コマンドラインの長さで断られることはなくなりました。
- `%` を含むディレクトリの下のプロジェクトも、clang と clang-cl でビルドできます。
- `PATH` の上のプログラムを、どのツールでも同じ方法で探します。動かないものは選ばずに飛ばします。
- `[build] cache` は使いません。`none` 以外の値は、警告して無視します。ビルドキャッシュは、このリリースには入っていません。

## これから

次のバージョンでは、テストを充実させます。

- **`cuno bench`**：テストと同じように書いたベンチマークを測れるようにします。
- **サニタイザとカバレッジ**：AddressSanitizer などのサニタイザと、カバレッジの計測を使えるようにします。
- **テストの時間制限**：終わらないテストを止められるようにします。
- **外部のテストフレームワーク**：GoogleTest、Catch2、doctest のテストを、`cuno test` で動かせるようにします。

目標は、GoogleTest で書いた今あるテストを、そのまま `cuno test` で動かすことです。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.5.0...v0.6.0)から、すべてのコミットと、そこにつながる PR をたどれます。
