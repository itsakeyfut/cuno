# cuno 0.1.0

*2026-11-26* `リリース`

![cuno 0.1.0](../../../assets/news/thumbnail.svg)

CMakeLists.txt も設定ファイルも書かずに、C/C++ のプロジェクトをすぐに始めたいと思ったことはありませんか？ cuno の最初のバージョン、0.1.0 で、それができるようになりました！

cuno は、C/C++ の開発に必要なものを 1 つのコマンドと 1 つの設定ファイルにまとめるツールです。名前は **C** と **Uno**（スペイン語・イタリア語で「1」）から取りました。C/C++ の開発に要るものが、これ 1 つでそろう。そんなツールを目指しています。

```sh
cuno new mygame
cd mygame
cuno fmt
cuno lint
cuno test
cuno run
```

<video src="../../../assets/news/cuno-0-1-0/new-to-run.webm" autoplay loop muted playsinline></video>

この 6 行が、0.1.0 でできるようになったことのすべてです。CMakeLists.txt も、`.clang-format` も `.clang-tidy` も書いていません。それでも、プロジェクトを作り、整形し、静的解析をかけ、テストして、実行するところまで進めます。

## なぜ cuno を作るのか

Rust を書いたことがある人なら、`cargo new` から始めて `cargo build`、`cargo test`、`cargo fmt`、`cargo clippy` まで、迷わずに進める気持ちよさを知っていると思います。C/C++ には、それがありません。

C/C++ でプロジェクトを始めようとすると、ビルドの設定には CMake、ビルドの実行には Ninja か MSBuild、ライブラリには vcpkg か Conan、テストには ctest と GoogleTest か Catch2、整形と静的解析には `.clang-format` と `.clang-tidy`……と、道具を 1 つずつ選び、それぞれの書き方で設定し、つなぎ合わせることになります。

その結果、こんな困りごとが当たり前になっています。

- 設定が読みにくく、たくさんのファイルに散らばっている
- IDE がないと、気軽に始められない
- テストの仕組みがばらばらで、導入するだけで一苦労する
- `-Werror` と `/WX` のような、コンパイラごとのフラグを覚えないといけない
- ライブラリを足すたびに、ハッシュ値を調べて設定を書かないといけない

これは個人の感覚だけではありません。ISO C++ の開発者調査でも、依存ライブラリの管理は長年「いちばんの困りごと」の上位にあり、CMake のプロジェクトの管理を挙げる人もたくさんいます。C++ の開発者の 3 分の 1 以上はユニットテストを書いておらず、その背景には導入の重さがあります。

C/C++ が悪いわけではありません。周りの道具がばらばらなだけです。だから、それを 1 つの体験にまとめたいと思いました。

## 目指すもの

ゴールははっきりしています。**cuno をインストールしたら、cuno のコマンドだけで C/C++ のプロジェクトを作り、開発を進められること。**

まずは、個人の開発者に「使っていて気持ちいい」と感じてもらうこと。その人が職場でも cuno を使い始めて、実務で見つかった問題が Issue になり、改善が PR として届く。そんな流れを作りたいと思っています。

特に大事にしているのは、ゲーム開発をはじめとする実務の C/C++ です。Windows と Visual Studio が中心の現場でもそのまま使えるように、Windows と MSVC を後回しにはしません。0.1.0 が Windows から始まるのも、そのためです。

## 0.1.0 でできること

ここからは、0.1.0 でできることを、ひとつずつ詳しく紹介します。この記事だけで、0.1.0 を使って開発を始められるように書いています。

### 動く環境とインストール

0.1.0 は **Windows x64** で動きます。コンパイラは、マシンにすでにあるものを使います。

- **MSVC**：Visual Studio、または Build Tools（「C++ によるデスクトップ開発」が入っていれば十分です）
- **clang と clang-cl**：LLVM のもの
- **clang-format と clang-tidy**：`cuno fmt` と `cuno lint` が使います。LLVM の 17 以降が必要です。

インストールは 2 通りあります。

- **リリースから**：[Releases](https://github.com/itsakeyfut/cuno/releases) から `cuno-0.1.0-x86_64-pc-windows-msvc.zip` をダウンロードし、隣の `.sha256` と照らし合わせてから展開して、`cuno.exe` のあるフォルダーを `PATH` に加えます。`cuno.exe` にはコード署名がないので、初めて動かすときに SmartScreen の警告が出ることがあります。

  ```powershell
  certutil -hashfile cuno-0.1.0-x86_64-pc-windows-msvc.zip SHA256
  ```

- **Cargo から**：`cargo install cuno`

何が見つかって、何が足りないかは、`cuno doctor` が教えてくれます（[下](#cuno-doctor)）。

### プロジェクトを作る：`cuno new`

```sh
cuno new mygame
```

`cuno new <パス>` は、そのパスに新しいディレクトリを作り、パッケージを置きます。

| オプション | 意味 | 既定 |
|---|---|---|
| `--lang <言語>` | `c` か `c++` | `c++` |
| `--edition <規格>` | 言語の規格（下の `edition` の値） | C++ は `c++20`、C は `c17` |
| `--name <名前>` | パッケージ名 | ディレクトリ名 |
| `--vcs <種類>` | `git` か `none` | `git` |

- `--edition` だけを書けば、言語は規格から決まります（`--edition c17` なら C）。`--lang c++ --edition c17` のように合わない組み合わせはエラーです。
- パッケージ名は、英字で始まり、英数字と `-` と `_` だけでできた名前です。Windows の予約名（`con`、`nul`、`com1` など）は使えません。
- 作る先のディレクトリがすでにあると、エラーになります。
- `--vcs git` では Git のリポジトリとして初期化します。すでにある Git のリポジトリの中なら、`git init` はしません。git が見つからないときは、警告を出してそのまま作ります。

作られるファイルは、次のとおりです。

| ファイル | 中身 |
|---|---|
| `cuno.toml` | `[package]` の `name`、`version`（`0.1.0`）、`lang`、`edition` だけ |
| `src/main.cpp`（C は `src/main.c`） | `src/calc.cpp` の関数を呼ぶ `main` |
| `src/calc.cpp` と `src/calc.h`（C は `.c` と `.h`） | 小さな関数と、そのテスト |
| `.gitignore` | `target/`、`.cuno/`、`compile_commands.json`、`.clang-format`、`.clang-tidy` |

### プロジェクトの形

cuno は、ディレクトリの形を押し付けません。何も書かなければ、次のように読みます。

- `src/main.cpp`（C は `src/main.c`）が実行ファイルの入口です。
- `src/bin/` の直下の C/C++ のソースは、1 ファイルが 1 つの実行ファイルになります（ファイル名が実行ファイル名です）。
- それ以外の `src/` のソースは、すべて一緒にコンパイルされて、各実行ファイルにリンクされます。
- `tests/` の直下のファイルは、1 ファイルが 1 つのテストの実行ファイルになります。
- `src/` はインクルードパスに入るので、`#include "calc.h"` のように書けます。

ソースの拡張子は `.c`、`.cpp`、`.cc`、`.cxx` で、拡張子で言語を決めます。C++ のパッケージに C のファイルを混ぜても構いません。そのファイルは C の既定の規格でコンパイルされます。

実行ファイルの名前や入口を自分で決めたいときは、`[[bin]]` を書きます（[下](#bin)）。

### ビルドと実行

| コマンド | すること |
|---|---|
| `cuno build` | ビルドする |
| `cuno run` | ビルドして実行する |
| `cuno check` | コンパイルが通るかだけを確かめる（リンクしない） |
| `cuno clean` | 出力先を消す |

`build`、`run`、`check`、`test` には、共通して次のオプションがあります。

| オプション | 意味 |
|---|---|
| `--release` | `release` プロファイルでビルドする |
| `--profile <名前>` | プロファイルを選ぶ。0.1.0 では `dev` と `release` だけ |
| `--compiler <名前>` | コンパイラを選ぶ（`msvc`、`clang`、`clang-cl`） |
| `--target-dir <パス>` | 出力先を変える |
| `-j, --jobs <数>` | 並列に動かす数。既定は CPU のコア数 |

どのコマンドでも、`-v`（詳しく表示する。ビルドでは実行したコンパイラのコマンドも出します）、`-q`（表示を最小限にする）、`--color <auto / always / never>` が使えます。

**`cuno run`** は、ビルドしてから実行ファイルを動かします。

- 実行ファイルが複数あるときは、`--bin <名前>` で選びます。選ばないとエラーになり、選べる名前が表示されます。
- `--` のあとの引数は、プログラムに渡されます（`cuno run -- --fullscreen`）。
- プログラムは、プロジェクトのルート（`cuno.toml` のある場所）を作業ディレクトリにして動きます。ゲームのアセットを相対パスで読むときの基準になります。
- `cuno run` の終了コードは、プログラムの終了コードそのものです。

**`cuno check`** は、既定ではプログラムのソースだけを確かめます。`--tests` ならテストのビルドだけを、`--all-targets` なら両方を確かめます。MSVC の `check` は、ビルドと同じコンパイルをしてオブジェクトを残すので、続く `cuno build` はリンクするだけで済みます。

**`cuno clean`** は、出力先をまるごと消します。`--release` か `--profile <名前>` を付ければ、そのプロファイルの出力だけを消します。cuno が作ったと分かる出力先（直下に `.cuno-target` という印のあるもの）しか消しません。

ビルドは、変わったファイルだけをコンパイルし直します。ヘッダーの変更も追いかけて、そのヘッダーを読むソースだけをコンパイルし直します。

#### 出力先

既定の出力先は `target/` です。

| 中身 | 場所 |
|---|---|
| `dev` の実行ファイル | `target/debug/` |
| `release` の実行ファイル | `target/release/` |
| オブジェクトなど | `target/<プロファイル>/obj/<パッケージ名>/` |
| テストのビルド | `target/<プロファイル>/test/<パッケージ名>/` |

出力先は、`--target-dir`、環境変数 `CUNO_TARGET_DIR`、`.cuno/config.toml`、`cuno.toml` の `[build] target-dir`、ユーザーの `config.toml` の順に、上にあるものが使われます。`cuno.toml` と `.cuno/config.toml` に書く出力先は、プロジェクトの中に限ります（`cuno clean` が、クローンしたプロジェクトにプロジェクトの外を消させないためです）。外に置きたいときは、ユーザーの `config.toml`、`CUNO_TARGET_DIR`、`--target-dir` のどれかで指定します。

#### エディタのために

`build`、`run`、`check`、`test`、`lint` を動かすたびに、プロジェクトの直下に `compile_commands.json` を書きます。clangd のようなエディタの補完が、設定なしでそのまま動きます。中身は、どのプロファイルでビルドしても「`dev` で、テストのコードも含めた」ものに固定しているので、エディタの解析がビルドのたびに揺れることはありません。

### `cuno.toml` に書けること

`cuno.toml` に書ける設定を、すべて並べます。書かなかった項目は既定の値になります。

#### `[package]`

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `name` | （必須） | 英字で始まり、英数字と `-`、`_` でできた名前 |
| `version` | （必須） | パッケージのバージョン（`"0.1.0"` など） |
| `lang` | `"c++"` | `"c"`、`"c++"` |
| `edition` | C++ は `"c++20"`、C は `"c17"` | `"c++17"`、`"c++20"`、`"c++23"`、`"c11"`、`"c17"`、`"c23"` |
| `description` | なし | 説明の文 |
| `license` | なし | SPDX の書き方のライセンス（`"MIT OR Apache-2.0"` など） |

`edition` は `lang` の言語に合わせて書きます（`lang = "c"` で `edition = "c++20"` はエラーです）。`c++23` と `c23` は、コンパイラが対応していればです。

`edition` がコンパイラに渡すフラグは、次のとおりです。

| `edition` | MSVC | clang-cl | clang |
|---|---|---|---|
| `c++17` / `c++20` | `/std:c++17` / `/std:c++20` | `/std:c++17` / `/std:c++20` | `-std=c++17` / `-std=c++20` |
| `c++23` | `/std:c++23`（cl 19.52 以上） | `/clang:-std=c++23` | `-std=c++23` |
| `c11` / `c17` | `/std:c11` / `/std:c17` | `/std:c11` / `/std:c17` | `-std=c11` / `-std=c17` |
| `c23` | `/std:clatest`（cl 19.37 以上） | `/clang:-std=c2x` | `-std=c2x` |

MSVC の `/std` の詳しい意味は [/std (言語標準バージョンの指定)](https://learn.microsoft.com/ja-jp/cpp/build/reference/std-specify-language-standard-version)、clang の `-std` は [Clang command line argument reference](https://clang.llvm.org/docs/ClangCommandLineReference.html) にあります。

#### `[toolchain]`

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `compiler` | 自動で選ぶ（Windows では MSVC が先） | `"msvc"`、`"clang"`、`"clang-cl"` |

- `msvc` は Microsoft Visual C++（cl.exe）です。
- `clang` は、GCC の形のフラグを使う Clang です。MSVC と同じ ABI（`--target=x86_64-pc-windows-msvc`）でビルドするので、MSVC でビルドしたライブラリと混ぜてリンクできます。
- `clang-cl` は、MSVC の形のフラグを使う Clang です。

コンパイラのバージョンに条件を付けたいときは、`[toolchain.version]` に書きます。

```toml
[toolchain.version]
msvc = ">=19.29"     # cl.exe のバージョン（Visual Studio の製品のバージョンではありません）
clang = ">=17, <19"
```

- キーは `msvc`、`clang`、`clang-cl` です。
- 値は、比較の演算子（`>=`、`>`、`<=`、`<`、`=`）とバージョンの組です。カンマで区切れば、いくつもの条件を合わせられます。
- 比べるのは、書いた桁までです（`"=19.40"` は `19.40.33811` に合います）。
- 確かめるのは、実際に使うコンパイラの条件だけです。`--compiler` で別のコンパイラに切り替えても、関係のない条件で止まることはありません。

#### `[build]`

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `warnings` | `"all"` | `"default"`、`"all"`、`"pedantic"` |
| `warnings-as-errors` | `false` | `true`、`false` |
| `defines` | `[]` | プリプロセッサの定義の配列（`["GAME_DEBUG", "VERSION=3"]`） |
| `include-dirs` | `[]` | インクルードパスの配列 |
| `links` | `[]` | リンクするライブラリの名前の配列（`["d3d12", "dxgi"]`）。`.lib` は付けずに書きます |
| `lib-dirs` | `[]` | ライブラリを探すパスの配列 |
| `link-flags` | `[]` | リンカにそのまま渡すフラグの配列 |
| `runtime` | `"dynamic"` | `"dynamic"`、`"static"` |
| `exceptions` | `true` | `true`、`false`（C++ だけ） |
| `rtti` | `true` | `true`、`false`（C++ だけ） |
| `target-dir` | `"target"` | 出力先のパス（`[build]` にだけ書けます） |

それぞれの値の意味です。

- `warnings`
  - `default`：コンパイラの既定の警告だけ。
  - `all`：ふつう勧められる警告を有効にします。既定です。新しいプロジェクトは、厳しめから始めた方があとで楽だからです。
  - `pedantic`：`all` に加えて、規格に厳密に従っているかも確かめます。
- `warnings-as-errors`：`true` で警告をエラーにします。CI で使うことを考えています。既定の `false` は、書きかけのコードでビルドが止まらないようにするためです。
- `runtime`
  - `dynamic`：C ランタイムを DLL としてリンクします。既定です。どのプロファイルでも、リリース版の C ランタイムを使います。
  - `static`：C ランタイムを実行ファイルに取り込みます。配るときに、ランタイムを一緒に配る必要がなくなります。
- `exceptions`：`false` で C++ の例外を使わないようにします。ゲーム開発でよく選ばれる設定です。
- `rtti`：`false` で RTTI（`dynamic_cast`、`typeid`）を使わないようにします。

これらの設定が、それぞれのコンパイラに渡るフラグは次のとおりです。覚えにくいフラグを覚える必要はありません。

| 設定 | MSVC | clang-cl | clang |
|---|---|---|---|
| `warnings = "default"` | なし | なし | なし |
| `warnings = "all"` | `/W4` | `/W4` | `-Wall -Wextra` |
| `warnings = "pedantic"` | `/W4 /permissive-` | `/W4 -Wpedantic` | `-Wall -Wextra -Wpedantic` |
| `warnings-as-errors = true` | `/WX` | `/WX` | `-Werror` |
| `defines` | `/D<定義>` | `/D<定義>` | `-D<定義>` |
| `include-dirs` | `/I<パス>` | `/I<パス>` | `-I<パス>` |
| `runtime = "dynamic"` | `/MD` | `/MD` | `-fms-runtime-lib=dll` |
| `runtime = "static"` | `/MT` | `/MT` | `-fms-runtime-lib=static` |
| `exceptions = true` | `/EHsc` | `/EHsc` | なし |
| `exceptions = false` | `/we4530 /D_HAS_EXCEPTIONS=0` | `/D_HAS_EXCEPTIONS=0` | `-fno-exceptions -D_HAS_EXCEPTIONS=0` |
| `rtti = false` | `/GR- /we4541` | `/GR- -Werror=rtti` | `-fno-rtti` |
| `links` | `<名前>.lib` | `<名前>.lib` | `-l<名前>` |
| `lib-dirs` | `/LIBPATH:<パス>` | `/LIBPATH:<パス>` | `-L<パス>` |

例外や RTTI を切ったとき、clang は `try` や `typeid` をエラーにしますが、cl と clang-cl は警告を出すだけで、デストラクタが動かないプログラムや、実行中に落ちるプログラムを作ってしまいます。cuno は `/we4530` や `-Werror=rtti` を足して、どのコンパイラでもビルドの段階で止めます。

それぞれのフラグの詳しい意味は、コンパイラのドキュメントにあります。

- MSVC：[警告レベル（/W4、/WX）](https://learn.microsoft.com/ja-jp/cpp/build/reference/compiler-option-warning-level)、[/permissive-](https://learn.microsoft.com/ja-jp/cpp/build/reference/permissive-standards-conformance)、[/D](https://learn.microsoft.com/ja-jp/cpp/build/reference/d-preprocessor-definitions)、[/I](https://learn.microsoft.com/ja-jp/cpp/build/reference/i-additional-include-directories)、[/MD、/MT](https://learn.microsoft.com/ja-jp/cpp/build/reference/md-mt-ld-use-run-time-library)、[/EH](https://learn.microsoft.com/ja-jp/cpp/build/reference/eh-exception-handling-model)、[/GR](https://learn.microsoft.com/ja-jp/cpp/build/reference/gr-enable-run-time-type-information)、[すべてのオプションの一覧](https://learn.microsoft.com/ja-jp/cpp/build/reference/compiler-options-listed-alphabetically)
- clang と clang-cl：[Clang command line argument reference](https://clang.llvm.org/docs/ClangCommandLineReference.html)、[警告の一覧（Diagnostic flags）](https://clang.llvm.org/docs/DiagnosticsReference.html)、[clang-cl について](https://clang.llvm.org/docs/UsersManual.html#clang-cl)

#### `[build.<コンパイラ>]`：生のフラグ

用意された設定で足りないときは、コンパイラごとに生のフラグを書けます。そのコンパイラを使うときだけ、設定から作るフラグのあとに渡します。

```toml
[build.msvc]
flags = ["/Zc:preprocessor"]

[build.clang]
flags = ["-Wshadow"]
```

`<コンパイラ>` は `msvc`、`clang`、`clang-cl` です。

#### `[platform.<OS>.build]` と `[profile.<名前>.build]`

OS ごと、プロファイルごとに、`[build]` と同じ項目を書けます。

```toml
[platform.windows.build]
defines = ["NOMINMAX"]
links = ["d3d12", "dxgi"]

[profile.dev.build]
defines = ["GAME_DEBUG"]
```

`<OS>` には `windows`、`linux`、`macos`、`android`、`wasm` を書けます（0.1.0 でビルドできるのは Windows だけです）。

設定は、`[build]`、`[platform.<OS>.build]`、`[build.<コンパイラ>]`、`[profile.<名前>.build]` の順に重なります。`defines` のような配列は、あとの設定の中身が足され、`warnings` のような 1 つの値は、あとの設定で上書きされます。

#### `[[bin]]`

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `name` | `package.name` | 実行ファイル名（パッケージ名と同じ決まり） |
| `path` | `src/main.cpp`（C は `src/main.c`） | 入口のソースのパス |
| `subsystem` | `"console"` | `"console"`、`"windows"` |

```toml
[[bin]]
name = "mygame"
path = "src/main.cpp"
subsystem = "windows"
```

- `subsystem = "windows"` にすると、コンソールのウィンドウを出さずに起動します。ゲームには欠かせない設定です。`WinMain` に書き換えなくても、ふつうの `main` のままで動きます（cuno がエントリポイントも指定します）。
- `[[bin]]` を 1 つでも書くと、`src/main.cpp`（C は `src/main.c`）と `src/bin/` を自動では探さなくなり、書いたものだけが実行ファイルになります。

| `subsystem` | MSVC と clang-cl | clang |
|---|---|---|
| `"console"` | `/SUBSYSTEM:CONSOLE` | `-Wl,/subsystem:console` |
| `"windows"` | `/SUBSYSTEM:WINDOWS /ENTRY:mainCRTStartup` | `-Wl,/subsystem:windows -Wl,/entry:mainCRTStartup` |

詳しくは [/SUBSYSTEM](https://learn.microsoft.com/ja-jp/cpp/build/reference/subsystem-specify-subsystem) と [/ENTRY](https://learn.microsoft.com/ja-jp/cpp/build/reference/entry-entry-point-symbol) にあります。

#### `[profile.dev]` と `[profile.release]`

| 項目 | `dev` の既定 | `release` の既定 | 受け付ける値 |
|---|---|---|---|
| `opt-level` | `0` | `3` | `0`、`1`、`2`、`3`、`"s"`（サイズ優先） |
| `debug-info` | `true` | `false` | `true`、`false` |
| `debug-assertions` | `true` | `false` | `true`、`false`（`false` で `assert` を無効にします） |
| `lto` | `false` | `false` | `true`、`false`（リンク時の最適化） |

| 設定 | MSVC | clang-cl | clang |
|---|---|---|---|
| `opt-level` `0` / `1` / `2` / `3` / `"s"` | `/Od` / `/O2` / `/O2` / `/O2` / `/O1` | MSVC と同じ | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` |
| `debug-info = true` | `/Z7`（リンクは `/DEBUG /INCREMENTAL:NO`） | `/Z7`（リンクは `/DEBUG`） | `-g` |
| `debug-assertions = false` | `/DNDEBUG` | `/DNDEBUG` | `-DNDEBUG` |
| `lto = true` | `/GL`（リンクは `/LTCG`） | `-flto` | `-flto` |

MSVC には `opt-level = 1` にあたる段階がないので、`/O2` を使います。詳しくは [/O](https://learn.microsoft.com/ja-jp/cpp/build/reference/o-options-optimize-code)、[/Z7](https://learn.microsoft.com/ja-jp/cpp/build/reference/z7-zi-zi-debug-information-format)、[/GL](https://learn.microsoft.com/ja-jp/cpp/build/reference/gl-whole-program-optimization)、[/LTCG](https://learn.microsoft.com/ja-jp/cpp/build/reference/ltcg-link-time-code-generation) にあります。

#### まだ使えないもの

次の設定は、名前だけ決めてあって、0.1.0 ではまだ使えません。書くとエラーになります。

- `compiler = "gcc"`（次のバージョンで対応します）
- `[test] framework` の `"gtest"`、`"catch2"`、`"doctest"`
- 独自のプロファイル（`inherits`）
- `[lib]`、`[dependencies]`、`[[build.rule]]`
- `--target` と `[target.<環境>]`（クロスコンパイル）

`[build] precompiled-header` と `[build] unity` は、書いても警告を出して無視します。

`cuno.toml` に cuno の知らないキーがあれば、警告を出して続けます。警告とエラーには、ファイルと行と列が付きます（`--> cuno.toml:12:1`）。

### マシンごとの設定：`.cuno/config.toml`

コンパイラの場所のような、マシンごとの設定は `.cuno/config.toml` に書きます。`cuno new` が `.gitignore` に入れるので、リポジトリには入りません。同じ形のファイルを `~/.cuno/config.toml` に置けば、そのマシンのすべてのプロジェクトに効きます。

```toml
[build]
target-dir = "D:/fast/target"  # 出力先
jobs = 16                      # 並列に動かす数

[toolchain]
compiler = "clang"             # このマシンで使うコンパイラ

[toolchain.paths]              # ツールの場所（自動で見つけるなら要りません）
clang = "C:/LLVM/bin/clang.exe"
clang-format = "C:/LLVM/bin/clang-format.exe"
clang-tidy = "C:/LLVM/bin/clang-tidy.exe"

[term]
color = "auto"                 # auto / always / never
verbose = false                # true なら、いつも -v を付けたように表示します
```

- `[toolchain.paths]` の `msvc` には、Visual Studio（または Build Tools）の**インストールディレクトリ**を書きます（`"C:/Program Files/Microsoft Visual Studio/2022/Community"` など）。ほかのツール（`clang`、`clang-cl`、`clang-format`、`clang-tidy`）には、実行ファイルのパスを書きます。
- 設定は、コマンドの引数、環境変数、`.cuno/config.toml`、`cuno.toml`、`~/.cuno/config.toml`、既定の値の順に、上にあるものが使われます。
- 環境変数は、`CUNO_HOME`（cuno の管理ディレクトリ。既定は `~/.cuno`）、`CUNO_COMPILER`（コンパイラ）、`CUNO_TARGET_DIR`（出力先）を読みます。`NO_COLOR` を設定すれば色が付かなくなります（`[term] color` を書けば、そちらが勝ちます）。
- `[build] cache` と `[alias]` は、0.1.0 では警告を出して無視します。

### テスト

テストの書き方は、2 通りあります。

| 書き方 | ヘッダー | 使えるところ |
|---|---|---|
| モダンな書き方 | `cuno/test.hpp` | C++20 以降。マクロを使いません |
| マクロの書き方 | `cuno/test.h` | C（C11 以降）と C++17。小文字のマクロです |

C++20 のモダンな書き方です。

```cpp
#ifdef CUNO_TEST
#include <cuno/test.hpp>

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add works", [] {
        expect(eq(add(1, 2), 3));     // 失敗しても続けます
        require(eq(add(0, 0), 0));    // 失敗したら、このテストを止めます
    });
};
#endif
```

| 使えるもの | すること |
|---|---|
| `suite` | テストのまとまり。静的変数にしておくと、中のテストが自動で登録されます |
| `test(名前, 関数)` | テストを 1 つ書きます |
| `expect(条件)` | 条件を確かめます。失敗しても続けます |
| `require(条件)` | 条件を確かめます。失敗したら、そのテストを止めます |
| `eq` / `ne` / `lt` / `le` / `gt` / `ge(a, b)` | 比べます。失敗したときに両辺の値を表示します |
| `approx(a, b, 誤差)` | 浮動小数点数を比べます |
| `throws<例外の型>(関数)` / `nothrow(関数)` | 例外が投げられるかを確かめます（例外が有効なときだけ） |
| `info(...)` | 失敗したときに一緒に表示する情報 |
| `skip(理由)` | そのテストを飛ばします |

C と C++17 のマクロの書き方です。

```c
#include <cuno/test.h>

cuno_test(add_works) {
    cuno_check_eq(add(1, 2), 3);     /* 失敗しても続けます */
    cuno_require_eq(add(0, 0), 0);   /* 失敗したら、このテストを止めます */
}
```

| 使えるもの | すること |
|---|---|
| `cuno_test(名前)` | テストを 1 つ書きます |
| `cuno_check(式)` / `cuno_require(式)` | 式が真かを確かめます |
| `cuno_check_false(式)` / `cuno_require_false(式)` | 式が偽かを確かめます |
| `cuno_check_eq` / `_ne` / `_lt` / `_le` / `_gt` / `_ge(a, b)` | 比べます（`cuno_require_` で始まるものもあります） |
| `cuno_check_approx(a, b, 誤差)` | 浮動小数点数を比べます |
| `cuno_info(...)` | 失敗したときに一緒に表示する情報 |
| `cuno_skip(理由)` | そのテストを飛ばします |

`check` と `expect` は失敗しても続け、`require` は失敗したらそのテストを止めます。`require` による中断は、例外を切ったビルドでも動きます。

`cuno test` の動き方です。

- `CUNO_TEST` は `cuno test` のときだけ定義されます。ソースの中のテストは `#ifdef CUNO_TEST` で囲めば、ふつうのビルドには入りません。`tests/` のファイルは囲まなくて構いません。
- テストは 1 つずつ別のプロセスで、並列に動きます。1 つのテストがクラッシュしても、ほかのテストの結果は残ります。
- テストの出力は捕まえておき、失敗したテストの分だけ表示します。`--nocapture` を付ければ、いつも表示します。
- `cuno test <文字列>` で、名前にその文字列を含むテストだけを動かせます。
- テストは、プロジェクトのルートを作業ディレクトリにして動きます。
- テストに時間の制限はありません。止まってしまったテストは、自分で中断します。

```
running 3 tests
test add works ... ok
test parse rejects empty ... FAILED
test slow path ... skipped

failures:
---- parse rejects empty ----
src/parser.cpp:42: eq(result, 0) failed
  left:  -1
  right: 0

test result: FAILED. 1 passed; 1 failed; 1 skipped; finished in 0.02s
```

### 整形：`cuno fmt`

`cuno fmt` は clang-format で整形し、`cuno fmt --check` は書き換えずに、整形されていないファイルがあれば失敗します（CI 向けです）。

```toml
[fmt]
style = "cuno"         # 基本のスタイル
indent-width = 4       # インデントの幅
column-limit = 100     # 1 行の最大の文字数
use-tabs = false       # タブでインデントするか
exclude = []           # 整形しないファイル（["third_party/**"] など）
```

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `style` | `"cuno"` | `"cuno"`、`"llvm"`、`"google"`、`"microsoft"`、`"mozilla"`、`"webkit"`、`"chromium"`、`"gnu"` |
| `indent-width` | `style` に従う（`cuno` なら 4） | 数 |
| `column-limit` | `style` に従う（`cuno` なら 100） | 数 |
| `use-tabs` | `style` に従う（`cuno` なら `false`） | `true`、`false` |
| `exclude` | `[]` | glob のパターンの配列 |

`indent-width`、`column-limit`、`use-tabs` は、書いたときだけ `style` の値を上書きします。`cuno` スタイルは LLVM をもとに、インデント 4、1 行 100 文字、波括弧は同じ行、ポインタは C++ なら `int* p`、C なら `int *p`、`#include` は自動で並べ替えます。

足りないときは、`[fmt.clang-format]` に clang-format のオプションを直接書けます。

```toml
[fmt.clang-format]
AllowShortFunctionsOnASingleLine = "Empty"
```

書けるオプションの一覧は、[Clang-Format Style Options](https://clang.llvm.org/docs/ClangFormatStyleOptions.html) にあります。

`exclude` のパターンは、プロジェクトのルートからのパスに当てます。`*` はディレクトリの区切りをまたがない 0 文字以上、`**` は 0 段以上のディレクトリ、`?` は区切り以外の 1 文字です。

### 静的解析：`cuno lint`

`cuno lint` は clang-tidy で解析し、`cuno lint --fix` は、自動で直せる指摘を直します。`compile_commands.json` のコマンドで解析するので、テストのコードも解析します。

```toml
[lint]
preset = "recommended" # チェックの基本のセット
allow = []             # 無効にするチェック
warn = []              # 警告にするチェック
deny = []              # エラーにするチェック
exclude = []           # 解析しないファイル
```

`preset` の値と、その中身です。

- `none`：チェックなし。`warn` と `deny` に書いたものだけをチェックします。
- `recommended`：誤検知が少なく、バグや性能に直結するもの。既定です。`bugprone-*`、`clang-analyzer-*`、`performance-*`、`modernize-*` の一部（`use-nullptr`、`use-override`、`make-unique`、`use-emplace` など）、`readability-isolate-declaration`（1 行に 1 つの宣言）。誤検知の多い `bugprone-easily-swappable-parameters` は外しています。
- `strict`：`recommended` に加えて、`readability-*`、`cppcoreguidelines-*`、`modernize-*` の残り。好みの問題の `modernize-use-trailing-return-type` と `readability-identifier-length` は外しています。

`allow`、`warn`、`deny` には、clang-tidy のチェックの名前（`bugprone-use-after-move`）か、ワイルドカード（`modernize-*`）を書きます。

- `allow`：そのチェックを無効にします。
- `warn`：指摘を警告として表示します。終了コードには影響しません。
- `deny`：指摘をエラーとして表示し、終了コードを 1 にします。

同じチェックがいくつかに当てはまるときは、具体的な名前がワイルドカードより勝ち、同じ具体さなら `deny`、`warn`、`allow` の順に勝ちます。

チェックの一覧と、それぞれが何を見るかは、[Clang-Tidy Checks](https://clang.llvm.org/extra/clang-tidy/checks/list.html) にあります。

エディタが読む `.clang-format` と `.clang-tidy` は、cuno が `cuno.toml` から書き出します。自分で書いた `.clang-format` がすでにあれば、上書きせずに残して、警告を出します。

### `cuno doctor`

`cuno doctor` は、マシンの環境を確かめて、問題ごとに直し方を表示します。

- 選ばれるコンパイラが使えるか（見つからない、バージョンの条件に合わない、Visual Studio の環境を解決できない、など）
- clang-format と clang-tidy が見つかるか
- 選ばれた Clang と clang-tidy が、使う MSVC の標準ライブラリに受け付けられるか
- 設定ファイルに誤りがないか

設定ファイルに誤りがあっても、`cuno doctor` は止まらずに、それも問題として報告します。`--compiler <名前>` で、確かめるコンパイラを選べます。問題がなければ終了コード 0、あれば 1 です。

### 終了コード

| コード | 意味 | 例 |
|---|---|---|
| `0` | 成功 | |
| `1` | コードや成果物の問題 | コンパイルエラー、テストの失敗、`fmt --check` で整形されていない、lint の `deny` |
| `2` | コマンドの使い方の誤り | 知らないオプション、引数が足りない |
| `3` | 設定や環境の問題 | `cuno.toml` の誤り、コンパイラが見つからない |
| `101` | cuno 自身の内部エラー | 想定外の失敗 |

CI で、コードの問題（1）と環境の問題（3）を見分けられるようにしています。

## これから

0.1.0 は、cuno の最初の一歩です。次のバージョンでは、こんなことに取り組みます。

- **GCC への対応**：MSVC と clang に続いて、GCC でも同じ流れ（`cuno new` から `cuno run` まで）が動くようにします。新しいコンパイラを足す手順も、ドキュメントにまとめます。
- **`cuno init`**：すでにあるディレクトリを、そのまま cuno のパッケージにできるようにします。
- **`cuno toolchain list` / `cuno toolchain default`**：マシンにあるコンパイラを一覧にして、ふだん使うものを選べるようにします。
- **`cuno self update`**：公開された最新のバージョンに、cuno 自身をコマンド 1 つで更新できるようにします。

その先では、`cuno add` でライブラリを足し、`cuno.lock` で同じバージョンを使い続けられるようにする予定です。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/commits/v0.1.0)から、すべてのコミットと、そこにつながる PR をたどれます。
