# cuno 0.6.0

*2026-12-15 · リリース*

![cuno 0.6.0](../../../assets/news/thumbnail.svg)

エンジンとゲームとエディタを、1 つのコマンドでまとめてビルドしたくありませんか？ そして、そのプログラムを Visual Studio のデバッガで止めて、中を覗きたくありませんか？ 0.6.0 で、どちらもできるようになりました！

0.6.0 は、毎日の開発を快適にするためのリリースです。複数のパッケージをまとめる**ワークスペース**、Visual Studio と VS Code との**連携**、大きなプロジェクトのための**ビルドの高速化**、そして設定をもっと楽に書くための仕組みが加わりました。

## ワークスペース

ゲームが大きくなると、エンジン、ゲーム本体、エディタのように、パッケージを分けたくなります。リポジトリのルートに `[workspace]` を持つ `Cuno.toml` を置けば、それらを 1 つにまとめて扱えます。

```toml
# リポジトリのルートの Cuno.toml
[workspace]
members = ["engine", "game", "editor"]   # メンバーのディレクトリ
exclude = ["tools/scratch"]             # 中にあるが、メンバーにしないパッケージ（任意）

[workspace.package]                     # メンバーがキーごとに受け継げる値
version = "0.3.0"
cxx-std = "c++20"

[workspace.dependencies]                # メンバーが名前で使える依存
sdl3 = "3.4"

[workspace.build]                       # すべてのメンバーに重なる設定
warnings-as-errors = true

[workspace.lint]
deny = ["bugprone-*"]
```

```toml
# engine/Cuno.toml
[package]
name = "engine"
version.workspace = true
cxx-std.workspace = true

[lib]

[dependencies]
sdl3 = { workspace = true }
```

ルートで `cuno build` すれば、メンバーがまとめてビルドされます。

```sh
cuno build
```

<video src="../../../assets/news/cuno-0-6-0/workspace.webm" autoplay loop muted playsinline></video>

### ルートとメンバー

- `[workspace]` を持つ `Cuno.toml` は、`[package]` を持てません。
- `members` には、メンバーのディレクトリをルートからの相対パスで並べます（`*` のようなパターンは使えません）。それぞれのディレクトリに、`[package]` を持つ `Cuno.toml` が要ります。
- メンバーがほかのメンバーを使うときは、これまでどおり `path` で依存します。
- ワークスペースの中にあって、`members` にも `exclude` にもないパッケージはエラーです。`exclude` にあるパッケージは、ワークスペースと関係のない単独のパッケージとして扱います。

### どこで動かすと、何が対象になるか

| 動かした場所 | 対象 |
|---|---|
| ワークスペースのルート（メンバーの外） | すべてのメンバー |
| メンバーの中 | そのメンバー |

ビルドのコマンド、`lint`、`fmt` には `-p <名前>`（`--package`。何度でも書けます）が加わり、どこで動かしても対象のメンバーを選べます。`cuno run` の対象に実行ファイルを持つメンバーが 2 つ以上あるときは、`-p` で選びます。

### 共有するもの

- **出力先**：ワークスペースのルートの `target/` 1 つです。2 つのメンバーの実行ファイルが同じ名前だとエラーになります。
- **`Cuno.lock`**：ルートに 1 つです。すべてのメンバーの依存を 1 つの関係として解決するので、同じライブラリは 1 つのバージョンにそろいます。
- **`compile_commands.json`**：ルートに 1 つで、どのメンバーをビルドしても、すべてのメンバーのソースが載ります。メンバーの中に古い `compile_commands.json` があれば、エディタがそちらを先に読むので、消すよう警告します。
- **`.cuno/config.toml`**：ルートのものを読みます。メンバーの中のものは読みません。
- **コンパイラ**：ワークスペースは 1 つのコンパイラを使います。メンバーごとに違うコンパイラが選ばれるとエラーです。
- 2 つのメンバーが共有する依存は 1 回だけビルドするので、その 2 つで `runtime`、`exceptions`、`rtti` が違うとエラーにして、`[workspace.build]` でそろえるよう案内します。
- メンバーのカスタムルールは、`allow-build` なしで動きます。メンバーは自分のパッケージだからです。
- `cuno run` とテストは、そのメンバーのルートを作業ディレクトリにして動きます。

### 受け継ぐ設定

| ワークスペースの表 | 重なる先のメンバーの表 |
|---|---|
| `[workspace.build]` | `[build]` |
| `[workspace.build.<コンパイラ>]` | `[build.<コンパイラ>]` |
| `[workspace.toolchain]` | `[toolchain]` |
| `[workspace.fmt]` | `[fmt]` |
| `[workspace.lint]` | `[lint]` |

- メンバーの表が上に重なり、配列は足され、1 つの値は上書きされます。
- ビルドの設定は、土台の `[build]`（下の `[base]`）、`[workspace.build]`、`[build]`、`[platform.<OS>.build]`、土台の `[build.<コンパイラ>]`、`[workspace.build.<コンパイラ>]`、`[build.<コンパイラ>]`、`[profile.<名前>.build]` の順に重なります。
- ワークスペースの表に書いたパス（`include-dirs`、`lib-dirs`、`exclude` など）は、ワークスペースのルートからのパスです。
- `[workspace.package]` の値は、メンバーが `<キー>.workspace = true` と書いたキーだけを受け継ぎます。書けるキーは `version`、`c-std`、`cxx-std`、`license` です。
- `[workspace.dependencies]` は `[dependencies]` と同じ書き方です。メンバーは `<名前> = { workspace = true }` で使い、`features` と `allow-build` だけを足せます。
- `[[workspace.build.rule]]` は書けません。カスタムルールはメンバーの `[[build.rule]]` に書きます。

## Visual Studio と VS Code で

### `cuno ide vs`

```sh
cuno ide vs
```

<video src="../../../assets/news/cuno-0-6-0/ide-vs.webm" autoplay loop muted playsinline></video>

- Visual Studio のソリューション `<名前>.sln` をプロジェクトの直下に、プロジェクトごとの `.vcxproj` を出力先の `ide/vs/` に書きます。ワークスペースなら、すべてのメンバーを 1 つのソリューションに入れます（名前はルートのディレクトリの名前です）。
- 各プロジェクトは、ビルドを cuno に任せる Makefile プロジェクトです。構成は `Debug`（cuno の `dev`）と `Release`（`release`）の 2 つで、Visual Studio のビルドは `cuno build`（`Release` では `--release`）を呼びます。
- 実行ファイルごとに 1 つのプロジェクトがあり、F5 でそのプロファイルの実行ファイルを、パッケージのルートを作業ディレクトリにしてデバッガで起動します。ブレークポイントを置いて止められます。
- IntelliSense のために、MSVC でのコンパイルと同じインクルードパス、定義、規格を書きます。
- `.sln` にはそのマシンの cuno の絶対パスが入るので、コミットするものではありません。`cuno new` と `cuno init` の `.gitignore` は `/*.sln` を書き、`.gitignore` に書かれていなければ警告します。
- Visual Studio のデバッガは PDB しか読めないので、GCC を選んでいると警告します。MSVC、clang-cl、clang（Windows）はそのまま使えます。
- Visual Studio が作る `.vcxproj.user`（コマンドライン引数などの設定）は書き換えません。
- Windows でだけ使えます。

### `cuno ide vscode`

```sh
cuno ide vscode
```

- `.vscode/tasks.json` と `.vscode/launch.json` を書きます。
- `tasks.json` には、`cuno build`（既定のビルドのタスク）、`cuno test`、実行ファイルごとの `cuno run` のタスクが入ります。コンパイラのエラーは、VS Code の問題の一覧に出ます。
- `launch.json` には、実行ファイルごとに、`cuno build` してから `dev` の実行ファイルをデバッガで起動する設定が入ります。デバッガは、MSVC、clang-cl、Windows の Clang では `cppvsdbg`、それ以外では `cppdbg`（macOS では lldb、ほかでは gdb）です。どちらも VS Code の C/C++ 拡張のものです。
- パスは `${workspaceFolder}` からの相対で書くので、コミットしてほかのマシンでも使えます。

どちらのコマンドも、cuno が書いた印のあるファイルだけを書き直します。手で書いたファイルは書き換えずに、警告します。

### `cuno metadata`

エディタやほかのツールのために、`cuno metadata` はプロジェクトの中身を JSON で標準出力に出します。

```sh
cuno metadata
```

<video src="../../../assets/news/cuno-0-6-0/metadata.webm" autoplay loop muted playsinline></video>

```json
{
  "version": 1,
  "workspace_root": null,
  "target_directory": "C:/work/app/target",
  "compiler": { "name": "msvc", "version": "19.52.37029" },
  "packages": [
    {
      "name": "app",
      "version": "0.1.0",
      "root": "C:/work/app",
      "manifest_path": "C:/work/app/Cuno.toml",
      "source": "root",
      "targets": [
        { "kind": "bin", "name": "app", "src": "C:/work/app/src/main.cpp",
          "outputs": { "dev": "C:/work/app/target/debug/app.exe", "release": "C:/work/app/target/release/app.exe" } }
      ],
      "dependencies": [ { "name": "glm", "version": "1.0.3", "source": "index" } ]
    }
  ]
}
```

| 欄 | 中身 |
|---|---|
| `version` | 形式のバージョン（今は `1`） |
| `workspace_root` | ワークスペースのルート。ワークスペースでなければ `null` |
| `target_directory` | 出力先 |
| `compiler` | ビルドが選ぶコンパイラ。選べなければ `null` |
| `packages` | メンバーと、すべての依存（依存の依存から順に） |
| `source` | `root`（ルートかメンバー）、または `cuno tree` と同じ取得元 |
| `targets` | `kind` が `bin`（実行ファイル）、`lib`（ライブラリ）、`test`（`tests/` のテスト）。`outputs` は `dev` と `release` の出力のパス |

パスはすべて絶対パスで、区切りは `/` です。ビルドはしません。

## 大きなプロジェクトを速く

### プリコンパイルヘッダー：`[build] precompiled-header`

```toml
[build]
precompiled-header = "src/pch.h"   # パッケージのルートからのパス
```

- cuno は、このヘッダーをパッケージのすべてのソースの先頭に含めます（MSVC と clang-cl は `/FI`、clang と GCC は `-include`）。ソースに `#include "pch.h"` を書く必要はありません。どのコンパイラでも、プリコンパイルヘッダーを使っても使わなくても、同じ意味でコンパイルするためです。
- 作り方はコンパイラごとに違います。MSVC と clang-cl は `/Yc` で作って `/Yu` で使い、clang は `.pch`、GCC は `.gch` を作ります。この違いは cuno が吸収します。
- プリコンパイルヘッダーはパッケージの言語で 1 つ作り、その言語のソースにだけ使います（C++ のパッケージの `.c` には含めません）。
- ヘッダーが変わると、それを使うソースをすべてビルドし直します。
- `compile_commands.json` と `cuno check` は、ヘッダーを含めるだけで、プリコンパイルヘッダーは使いません（clangd はコンパイラのプリコンパイルヘッダーを読めないためです）。
- テストのビルドにも使います。依存のパッケージには使いません。
- あとの層で `precompiled-header = ""` と書けば、前の層のものを使わなくできます（`[profile.release.build]` で release だけ切る、など）。

### ユニティビルド：`[build] unity`

```toml
[build]
unity = true
unity-exclude = ["src/legacy/*.cpp"]   # まとめないソース（任意）
```

- `cuno build` と `cuno run` のビルドで、本体のソースをパスの順に並べ、言語ごとに **8 個ずつ** 1 つのファイルにまとめてコンパイルします。8 個ずつなら並列にコンパイルでき、1 つのソースを変えたときにビルドし直すのも、そのまとまりだけで済みます。
- 実行ファイルの入口、`tests/` のテスト、カスタムルールが作ったソースはまとめません。
- `cuno test` のテストのビルドと `cuno check` は、まとめずにソースを 1 つずつコンパイルします。
- `unity-exclude` に合うソースは、まとめずに 1 つでコンパイルします。同じ名前の `static` 関数を持つなど、まとめるとコンパイルできないソースに使います。どのソースにも合わないパターンは警告します。
- **気をつけること**：まとめると、1 つのソースの `using namespace`、マクロ、`#pragma` が、同じまとまりの後ろのソースにも効きます。どれもコンパイルエラーにならず、呼ばれる関数や値が変わることがあります。ユニティビルドは、これを承知で使うものです。

どちらも、使うと決めたときだけ効きます。

## 設定をもっと楽に

### 独自のプロファイル

`dev` と `release` のほかに、プロファイルを作れます。`--profile <名前>` で使います。

```toml
[profile.profiling]
inherits = "release"   # 継承元（dev、release、ほかの独自のプロファイル）
debug-info = true

[profile.profiling.build]
defines = ["PROFILING"]
```

- 独自のプロファイルには `inherits` が必須です。継承をたどると、最後は `dev` か `release` に着きます。
- 値は継承元から順に重なり、書いたものが上書きします。`[profile.<名前>.build]` も、継承元のものの上に重なります。
- 出力先は `target/<名前>/` です。名前は英字で始まり、英数字と `-`、`_` でできたものです。`debug`、`release`、`recipes`、`ide`、`cross` と、Windows の予約名は使えません。
- 依存も、そのプロファイルでビルドします。

### `[alias]`：コマンドの別名

```toml
[alias]
b = "build"                                    # 空白で区切ります
rr = ["run", "--release", "--bin", "my app"]   # 空白を含む引数は配列で
```

- `.cuno/config.toml` と `~/.cuno/config.toml` に書けます。同じ名前は、プロジェクトの方が勝ちます。
- `cuno rr -- x` は `cuno run --release --bin "my app" -- x` として動きます。別名の前には `-q`、`-v`、`--color` を書けます。
- 組み込みのコマンドの名前（`build` など）は別名にできません。別名の行き先は、組み込みのコマンドでなければなりません（別名から別名へは行けません）。

### `[base]`：複数のリポジトリで土台を共有する

会社やチームのいくつものリポジトリで、同じ警告や lint の規則を使いたいときは、土台のファイルを 1 つ共有できます。

```toml
# Cuno.toml
[base]
git = "https://example.com/company/cuno-base.git"
tag = "v3"                  # tag、rev、branch のどれか 1 つ
file = "cuno-base.toml"     # リポジトリの中のファイル（既定は cuno-base.toml）

# または、ディスクの上のファイル
# [base]
# path = "../company/cuno-base.toml"
```

```toml
# cuno-base.toml（土台）
[build]
warnings = "pedantic"
warnings-as-errors = true

[toolchain]
compiler = "clang"

[lint]
deny = ["bugprone-*"]
```

- 土台に書けるのは、`[build]`、`[build.<コンパイラ>]`、`[toolchain]`、`[fmt]`、`[lint]` だけです。パスを持つキー（`include-dirs` など）とカスタムルールは書けません。
- 土台は、いちばん下の層として重なります。プロジェクトに書いたものが上書きします。
- `[base]` は、単独のパッケージか、ワークスペースのルートに書けます（メンバーには書けません）。
- Git の土台は依存と同じく取ってきて、使ったコミットを `Cuno.lock` に記録します。`cuno update` で選び直します。

### `cuno init` が手書きの設定を取り込む

`cuno init` は、ディレクトリにある手書きの `.clang-format` と `.clang-tidy` を、`Cuno.toml` の `[fmt]` と `[lint]` に取り込み、そのファイルを cuno が書くものに置き換えます。

- `.clang-format` の `BasedOnStyle` は `style` に、`IndentWidth` と `ColumnLimit` は `indent-width` と `column-limit` に、`UseTab` は `use-tabs` になります。それ以外のキーは、そのまま `[fmt.clang-format]` に入ります。
- `.clang-tidy` の `Checks` は `preset`、`allow`、`warn`、`deny` に、`WarningsAsErrors` は `deny` に、`CheckOptions` は `[lint.check-options]` になります。
- 取り込みは一度だけで、そのあとの正は `Cuno.toml` です。取り込めないキー（`HeaderFilterRegex` など）があれば、何も書かずにエラーにします。

## レシピインデックスに 4 つのライブラリ

レシピインデックスに、**Dear ImGui**、**nlohmann/json**、**spdlog**、**tinygltf** が加わりました。

| ライブラリ | 中身 | 種類 |
|---|---|---|
| **Dear ImGui** | ゲームやツールの中に置く UI | ソースの一覧からビルド |
| **nlohmann/json** | JSON の読み書き | ヘッダーだけ |
| **spdlog** | 速いログ | ヘッダーだけ |
| **tinygltf** | glTF のモデルの読み込み | ソースの一覧からビルド |

上流にビルドの仕組みがないライブラリ（Dear ImGui、tinygltf）は、レシピにソースの一覧を書き、cuno が自分のコンパイラで静的ライブラリにします。CMake も Ninja も要りません。Dear ImGui は、`features = ["glfw"]` のように、バックエンドを features で選べます。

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

- **`[build] cache` は使いません。** `none` 以外の値は、警告して無視します。ビルドキャッシュは、このリリースには入っていません。
- **`safec`** は、コンパイラの名前として受け付けなくなりました。ほかの知らない名前と同じ扱いです。
- Windows では、リンクとアーカイブの引数をレスポンスファイルで渡します。大きなプログラムが、コマンドラインの長さで断られることはなくなりました。
- `%` を含むディレクトリの下のプロジェクトも、clang と clang-cl でビルドできます。LLVM のリンカが書き込めない `%` を含む出力先は、直し方を添えて断ります。
- `PATH` の上のプログラムを、どのツールでも同じ方法で探します。動かないものは選ばずに飛ばします。
- シンボリックリンクを含む配布物も、Windows で展開できます。tar が名前を変えてしまう配布物は断ります。
- cuno が表示する外からの文字列は、その種類に合わせてエスケープします。

## アップグレードするときにすること

0.5.0 から 0.6.0 に上げるときは、次の 2 つを確かめてください。

- **`[build] cache` を `none` 以外にしていたら、外してください。** 書いたままでも動きますが、警告が出ます。
- **`.gitignore` に `/*.sln` を足してください**（`cuno ide vs` を使うなら）。0.6.0 の `cuno new` と `cuno init` は書きますが、それより前に作ったプロジェクトにはありません。

## これから

次のバージョンでは、テストを充実させます。

- **`cuno bench`**：テストと同じように書いたベンチマークを測れるようにします。
- **サニタイザとカバレッジ**：AddressSanitizer などのサニタイザと、カバレッジの計測を使えるようにします。
- **テストの時間制限**：終わらないテストを止められるようにします。
- **外部のテストフレームワーク**：GoogleTest、Catch2、doctest のテストを、`cuno test` で動かせるようにします。

目標は、GoogleTest で書いた今あるテストを、そのまま `cuno test` で動かすことです。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.5.0...v0.6.0)から、すべてのコミットと、そこにつながる PR をたどれます。
