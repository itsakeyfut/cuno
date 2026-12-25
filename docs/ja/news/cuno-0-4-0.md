# cuno 0.4.0

*2026-12-06* `リリース`

![cuno 0.4.0](../../../assets/news/thumbnail.svg)

SDL3 のようなライブラリを、CMake と格闘せずに 1 行で追加したくありませんか？ 0.4.0 でできるようになりました！

このリリースは、cuno にとって大きな節目です。0.3.0 で cuno の形式のパッケージを依存にできるようになりましたが、世の中の C/C++ のライブラリのほとんどは、cuno のことなど知りません。0.4.0 では、そうした**すでにあるライブラリを、`cuno add` の 1 行で使える**ようにしました。

```sh
cuno add sdl3
```

<video src="../../../assets/news/cuno-0-4-0/add-sdl3.webm" autoplay loop muted playsinline></video>

これだけです。SDL のソースを取ってくるのも、CMake でビルドするのも、インクルードパスとライブラリを通すのも、DLL を実行ファイルの隣に置くのも、すべて cuno がやります。

## `cuno add sdl3` から `cuno run` まで

SDL3 を足したら、あとはいつもどおりにコードを書くだけです。

```cpp
#include <SDL3/SDL.h>
#include <cstdio>

int main(int, char**) {
    const int v = SDL_GetVersion();
    std::printf("Hello from SDL %d.%d.%d\n", SDL_VERSIONNUM_MAJOR(v), SDL_VERSIONNUM_MINOR(v), SDL_VERSIONNUM_MICRO(v));
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-4-0/run-sdl3.webm" autoplay loop muted playsinline></video>

最初の `cuno run` では、cuno が CMake と Ninja を取ってきて、SDL3 を上流のリリースからビルドします。CMake を自分で入れておく必要はありません。ビルドした SDL3 は cuno home に置かれ、ほかのプロジェクトでも、`cuno clean` のあとでも使い回されます。2 回目からは、自分のコードをコンパイルするだけです。

0.3.0 の「これから」で掲げた目標は、「SDL3 を使ったプロジェクトを `cuno add sdl3` と `cuno run` だけで動かすこと」でした。それが、ここで実現しました。

## レシピインデックス

`cuno add sdl3` が動くのは、cuno に**レシピインデックス**が入っているからです。レシピには、そのライブラリをどこから取ってきて、どうビルドするかが書いてあります。0.4.0 のレシピは、**SDL3** と **Vulkan SDK** の 2 つです。

```toml
name = "sdl3"
kind = "shared"
build-system = "cmake"
license = "Zlib"
links = ["SDL3"]

[[version]]
version = "3.4.22"
url = "https://github.com/libsdl-org/SDL/releases/download/release-3.4.22/SDL3-3.4.22.tar.gz"
sha256 = "60311d7eb782ba4db8dcf29c01c25e04071973a464a31dd96016dcdbe3ec9427"
```

- インデックスは cuno の実行ファイルに入っていて、ネットワークから取ってくることはありません。新しいライブラリや新しいバージョンは、cuno の更新と一緒に届きます。
- ソースは、上流の配布物をそのまま使います。取ってきたソースは、レシピの SHA-256 と照らし合わせてからビルドします。違えば、何もビルドせずにエラーにします。

### `Cuno.toml` には名前とバージョンだけ

レシピのライブラリは、名前とバージョンの条件だけで書きます。取得元の URL も、ビルドのしかたも書く必要はありません。

```toml
[dependencies]
sdl3 = "3.4"                                    # 3.4 以上 4.0 未満
sdl3 = { version = "3.4", features = ["vulkan"] }  # 機能を選ぶとき（下）
```

- バージョンは、依存の関係の中でそのライブラリに付いたすべての条件を満たす、いちばん新しいものを選びます。
- 選んだバージョンと、ソースの SHA-256 を `Cuno.lock` に記録します。
- `cuno add <名前>` は、レシピのいちばん新しいバージョンで `[dependencies]` に書きます。

### レシピのビルド

| | |
|---|---|
| ビルドシステム | CMake と Ninja。cuno がバージョンを決めて、初めて要るときに公式の配布物を取ってきます（`Fetching CMake 4.5.1`、`Fetching Ninja 1.13.2`）。マシンに入っている CMake は使いません |
| コンパイラとランタイム | パッケージと同じコンパイラ（種類とバージョン）と、同じ `runtime` でビルドします |
| 構成 | プロファイルによらず、いつも最適化とデバッグ情報あり（CMake の `RelWithDebInfo`） |
| 置き場所 | cuno home の `builds/` に置き、プロジェクトでは出力先の `recipes/<名前>/` に写して使います |
| 使い回し | ソース、バージョン、コンパイラ、ランタイム、features、CMake と Ninja のバージョンがすべて同じなら、ビルドし直さずに使います |

- 利用者の環境変数のうち、ビルドの中身を変えうるもの（`CC`、`CXX`、`CFLAGS`、`CMAKE_` で始まるもの、`<パッケージ>_ROOT` など）は、CMake に渡しません。マシンの設定で、同じ `Cuno.toml` から違うライブラリができないようにするためです。
- レシピのライブラリのヘッダーは、システムヘッダーとして扱います。ライブラリの中の警告で、自分のビルドが `warnings-as-errors` で止まることはありません。
- DLL は、実行ファイルの隣に置かれます。
- CMake のどれかの段階が失敗すると、その出力を見せて、ビルドの失敗にします。

### 手元のレシピを試す

自分でレシピを書きたいときは、ユーザーの `~/.cuno/config.toml` に、手元のディレクトリをインデックスとして書けます。

```toml
[index]
path = "D:/recipes"
```

インデックスのファイルは `<名前の先頭 2 文字>/<名前>.toml`（`sd/sdl3.toml`）です。`[index]` はユーザーの設定にだけ書けます。プロジェクトに置くと、ビルドする人ごとに使うレシピが変わってしまうからです。

## 機能を選ぶ：`features`

レシピが機能（features）を用意していれば、`features` で選べます。

```toml
[dependencies]
sdl3 = { version = "3.4", features = ["vulkan"] }
```

- レシピは、feature ごとに足す CMake の設定を書きます。
- 同じライブラリに、いくつかのパッケージが違う features を求めたときは、そのすべてを有効にして 1 回ビルドします。
- 既定で有効になる feature はありません。レシピにない feature を求めると、レシピが持つ features を添えてエラーにします。
- `features` は、レシピのライブラリにだけ書けます。`path`、`git`、`url` の依存には書けません。
- 0.4.0 に入っている 2 つのレシピは、まだ features を持っていません。

## インストール済みのライブラリを使う：`system = true`

Vulkan SDK のように、ふつうはインストーラーで入れるものもあります。そうしたライブラリは、`system = true` でインストール済みのものを使えます。

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

- cuno は、レシピに書かれた環境変数（Vulkan なら `VULKAN_SDK`）からインストール先を見つけて、そのヘッダーとライブラリを使います。
- バージョンはインストール先のディレクトリの名前から読み（`C:\VulkanSDK\1.4.341.1` なら `1.4.341`）、`version` の条件と照らし合わせます。
- インストール済みのものを使うことと、見つけたバージョンを `Cuno.lock` に記録します。別のバージョンを入れ直せば、ビルドし直します。
- `cuno tree` では `vulkan v1.4.341 (system)` と出ます。
- ソースからビルドできないレシピ（Vulkan SDK）は、`system = true` でしか使えません。`cuno add vulkan` は、インストール済みのバージョンで `system = true` を書きます。
- 環境変数がない、バージョンが条件に合わない、といったときは、入れ方を添えてエラーにします。

## ライセンスも見える

ライブラリを使うなら、そのライセンスも知っておきたいところです。`cuno tree` は、依存ごとのライセンスを並べて表示します。

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-4-0/tree.webm" autoplay loop muted playsinline></video>

ライセンスは、cuno の形式のパッケージなら `[package] license` に、レシピなら `license` に、SPDX の式で書きます。ビルドするたびに、次の場合は警告します（ビルドは止めません）。

- **LGPL** のライブラリを静的にリンクするとき：配るときに、利用者が差し替えられる形で配る義務があります。
- **GPL** と **AGPL** のライブラリをリンクするとき：義務がプログラム全体に及びます。
- ライセンスが SPDX の式として読めないとき。

`OR` で GPL でないライセンスを選べるものや、`WITH` で例外の付いたもの（GCC のランタイムの例外など）は、警告しません。

## `cuno vendor`：依存をリポジトリに置く

```sh
cuno vendor
```

- 取ってくる依存のソースをプロジェクトの `vendor/<名前>-<バージョン>/` に写し、`.cuno/config.toml` に `[vendor] dir = "vendor"` を書きます。
- そのあとのビルドは、依存を取ってこずに `vendor/` のソースを使います。社内のネットワークの都合や、長く残すプロジェクトのために、依存をまるごと手元に置いておけます。
- 写すのは、Git と URL の依存と、レシピのライブラリのソースです。`path` の依存、インストール済みのもの、CMake と Ninja は写しません。
- `vendor/`、`.cuno/config.toml`、`Cuno.lock` をコミットすれば、ほかのマシンでも依存を取ってこずにビルドできます。`cuno new` の `.gitignore` は `.cuno/` を無視するので、cuno はそのことを警告し、`git add -f .cuno/config.toml` を案内します。
- `vendor/` の中のソースを書き換えて構いません。ビルドは書き換えたソースを使います。

## カスタムルール：`[[build.rule]]`

ゲームを作っていると、シェーダーのコンパイルのように、ソースから何かを作る手順がどうしても出てきます。`[[build.rule]]` で、その手順を `Cuno.toml` に書けるようになりました。

```toml
[[build.rule]]
inputs  = ["shaders/*.frag"]
command = ["glslc", "{in}", "-o", "{out}"]
outputs = ["shaders/{stem}.spv"]
```

<video src="../../../assets/news/cuno-0-4-0/rule.webm" autoplay loop muted playsinline></video>

| 項目 | 書くもの |
|---|---|
| `inputs` | 変換するファイルの glob の配列（プロジェクトのルートからのパス） |
| `command` | 動かすコマンドの配列。シェルを通さず、1 つの要素が 1 つの引数になります。最初の要素がプログラムです |
| `outputs` | 入力 1 つごとに作るファイルの配列（ルールの生成先からのパス） |

`command` と `outputs` には、入力ごとに置き換わるプレースホルダーを書けます。

| プレースホルダー | 中身 | 使える場所 |
|---|---|---|
| `{in}` | 入力のパス | `command` |
| `{stem}` | 入力のファイル名から、最後の拡張子を除いたもの（`a.vert.glsl` なら `a.vert`） | `command`、`outputs` |
| `{dir}` | 入力のディレクトリ（`shaders/ui/a.glsl` なら `shaders/ui`） | `command`、`outputs` |
| `{out}` | 出力のパス（`outputs` が 1 つのときだけ） | `command` |
| `{gendir}` | ルールの生成先のディレクトリ | `command` |
| `{depfile}` | 依存ファイルのパス | `command` |

- ルールは、入力 1 つごとに 1 回、プロジェクトのルートで、ビルドと同じ環境で動きます。
- 生成先は `target/<プロファイル>/gen/<パッケージ名>/` です。
- **作ったファイルの扱い**：C/C++ のソース（`.c`、`.cpp`、`.cc`、`.cxx`）は、パッケージと一緒にコンパイルされます。生成先はインクルードパスに入るので、作ったヘッダーを `#include` できます。それ以外（`.spv` など）は作るだけです。
- **いつ動くか**：入力が変わったときだけ、もう一度動きます。コマンドが `{depfile}` に読んだファイルを Makefile の形で書けば、それも入力として追いかけます。
- `build`、`run`、`test`、`check`、`lint` は、自分の仕事の前に、古くなったルールを動かします。
- `[platform.<OS>.build]` や `[profile.<名前>.build]` のルールは、`[build]` のルールに足されます。
- **依存のルール**：依存のパッケージのルールは、知らないプログラムが勝手に動かないよう、自分の `[dependencies]` でその依存に `allow-build = true` を書いたときだけ動きます。許していない依存にルールがあれば、何も動かさずにエラーにします。

  ```toml
  [dependencies]
  shaders = { path = "../shaders", allow-build = true }
  ```

- 入力のパターンがどのファイルにも合わない、2 つのルールが同じファイルを作る、コマンドのプログラムが見つからない、といったときは、何も動かさずにエラーにします。ルールが成功したのに、宣言した出力を作らなかったときも失敗にします。

## 言語の規格は `c-std` と `cxx-std` に

`Cuno.toml` の `lang` と `edition` をやめて、言語ごとに規格を書くようにしました。

```toml
[package]
name = "game"
version = "0.1.0"
cxx-std = "c++20"
```

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `cxx-std` | `"c++20"` | `"c++17"`、`"c++20"`、`"c++23"` |
| `c-std` | `"c17"` | `"c11"`、`"c17"`、`"c23"` |

- それぞれ、その言語のソースをコンパイルする規格です。C++ のパッケージの `.c` は `c-std` で、C のパッケージの `.cpp` は `cxx-std` でコンパイルします。書いていない言語のソースは、その言語の既定の規格です。
- **パッケージの言語**は、`c-std` だけを書けば C、それ以外（`cxx-std` だけ、両方、どちらもなし）は C++ です。パッケージの言語は、既定の入口（`src/main.c` か `src/main.cpp`）と、`.h` をどちらの言語として扱うかを決めます。
- もう一方の言語の値（`c-std = "c++20"`）を書くと、正しいキーを案内するエラーにします。
- 規格は、コンパイラごとに次のフラグになります。

  | 規格 | MSVC | clang-cl | clang | GCC |
  |---|---|---|---|---|
  | `cxx-std` `c++17` / `c++20` | `/std:c++17` / `/std:c++20` | `/std:c++17` / `/std:c++20` | `-std=c++17` / `-std=c++20` | `-std=c++17` / `-std=c++20` |
  | `cxx-std` `c++23` | `/std:c++23`（cl 19.52 以上） | `/clang:-std=c++23` | `-std=c++23` | `-std=c++23`（GCC 11 以上） |
  | `c-std` `c11` / `c17` | `/std:c11` / `/std:c17` | `/std:c11` / `/std:c17` | `-std=c11` / `-std=c17` | `-std=c11` / `-std=c17` |
  | `c-std` `c23` | `/std:clatest`（cl 19.37 以上） | `/clang:-std=c2x` | `-std=c2x` | `-std=c2x` |

`cuno new` のオプションも変わりました。

| オプション | 意味 | 既定 |
|---|---|---|
| `--std <規格>` | 規格。言語もこれで決まります（`c11`、`c17`、`c23` なら C） | `c++20` |
| `--compiler <名前>` | `Cuno.toml` の `[toolchain] compiler` に書くコンパイラ | 書かない |

`--lang` と `--edition` はなくなりました。

## そのほかの変更

- **`[lint.check-options]`**：clang-tidy のチェックに、そのオプションを渡せます。チェックごとのオプションは [Clang-Tidy Checks](https://clang.llvm.org/extra/clang-tidy/checks/list.html) のそれぞれのページにあります。

  ```toml
  [lint.check-options.readability-identifier-naming]
  ClassCase = "CamelCase"
  ```

- **依存の `Compiling` の行**：依存のパッケージをコンパイルするときも、その名前で `Compiling` の行が出ます。
- **クラッシュの名前**：`cuno run` と `cuno test` は、プログラムが Windows のクラッシュの終了コードで終わったとき、その意味も示します（`ended with exit code 0xC0000005, access violation`）。

  | 終了コード | 名前 | よくある原因 |
  |---|---|---|
  | `0xC0000005` | `access violation` | null や解放済みのメモリへのアクセス |
  | `0xC00000FD` | `stack overflow` | 深すぎる再帰、大きなローカル配列 |
  | `0xC0000094` | `integer division by zero` | 整数の 0 での除算 |
  | `0xC0000095` | `integer overflow` | `INT_MIN / -1` |
  | `0xC000001D` | `illegal instruction` | CPU が持たない命令 |
  | `0xC0000096` | `privileged instruction` | ユーザーモードで使えない命令 |
  | `0xC0000374` | `heap corruption` | 二重解放、範囲の外への書き込み |
  | `0xC0000409` | `fail fast` | Release ビルドの `abort()`、`__fastfail` |
  | `0x80000003` | `breakpoint` | デバッガなしでの `__debugbreak()` |
  | `0xC0000135` | `DLL not found` | 必要な DLL が見つからない |
  | `0xC0000139` | `entry point not found` | DLL に必要な関数がない |

- **テストの色と名前**：テストの結果（`ok`、`FAILED`）に色が付きます。C とマクロの書き方のテストは、名前を文字列で書くようになりました（`cuno_test("add works")`）。空白や日本語も書けます。
- **何も登録しないテストのファイル**：`tests/` に、テストを 1 つも登録しないファイルがあれば、失敗にします。
- **安全のために**：
  - cuno のメッセージに入った、目に見えない文字や向きを変える文字はエスケープして表示します。1 つのメッセージは 1 行にするので、値が別のメッセージになりすますことはできません。
  - 認証情報を含む依存の URL は受け付けず、`cuno add` もそれを表示しません。
  - clang の `CCC_OVERRIDE_OPTIONS` はコンパイラに渡しません。
- **依存の規格の確認**：依存の規格をコンパイラが受け付けるか、C++ のコンパイルが使う標準ライブラリをコンパイラが受け付けるかを、それぞれのコンパイルと同じ設定で確かめるようになりました。`cuno check` は、ビルドしない依存には何も求めません。

## アップグレードするときにすること

0.3.0 から 0.4.0 に上げるときは、**`Cuno.toml` の `lang` と `edition` を、`c-std` か `cxx-std` に書き換えてください。** 0.4.0 は `lang` と `edition` を読みません。

C++ のパッケージなら、次のように書き換えます。

```toml
# 0.3.0
[package]
name = "game"
version = "0.1.0"
lang = "c++"
edition = "c++20"

# 0.4.0
[package]
name = "game"
version = "0.1.0"
cxx-std = "c++20"
```

C のパッケージなら、`lang = "c"` と `edition = "c17"` を `c-std = "c17"` の 1 行にします。C++ のパッケージに C のファイルがあり、その規格を決めたいときは、`cxx-std` と `c-std` の両方を書きます。

`cuno new` を使うスクリプトがあれば、`--lang` と `--edition` を `--std` に書き換えます（`--lang c --edition c17` は `--std c17` です）。

## これから

次のバージョンでは、いよいよ Windows の外に出ます。

- **Linux と macOS への対応**：cuno 自体の配布も含めて、Linux と macOS でも同じ流れが動くようにします。
- **クロスコンパイル**：`--target` で、Windows から Android や WebAssembly 向けにビルドできるようにします。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.3.0...v0.4.0)から、すべてのコミットと、そこにつながる PR をたどれます。
