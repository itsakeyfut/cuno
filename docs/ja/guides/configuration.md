# 設定

このページを読むと、`Cuno.toml` に何をどう書くかと、コンパイラ・OS・プロファイルごとの設定、マシンごとの設定がどう重なるかが分かります。

## 設定ファイルは 3 つ

| ファイル | 書くもの | Git |
|---|---|---|
| `Cuno.toml` | プロジェクトの設定。チームで共有する | 入れる |
| `.cuno/config.toml` | このプロジェクトでの、このマシンの設定（コンパイラの場所、出力先など） | 入れない |
| `~/.cuno/config.toml`（ユーザー単位） | このマシンの全プロジェクトの設定 | — |

- `.cuno/config.toml` とユーザー単位の `config.toml` は同じ形式です。ユーザー単位のものは、cuno の管理ディレクトリ（既定は `~/.cuno`）に置きます（[manifest.md](../specs/manifest.md#2-階層の設定)）。
- `cuno new` は `.cuno/` を `.gitignore` に書きます（[commands.md](../specs/commands.md#生成するもの)）。
- `Cuno.toml` は、カレントディレクトリから親へさかのぼって探します。プロジェクトのサブディレクトリからでも `cuno build` できます（[manifest.md](../specs/manifest.md#プロジェクトの探し方とパスの基準)）。

## `Cuno.toml` の基本

`cuno new` が書く `Cuno.toml` は、パッケージの名前と版、規格だけです。ほかの項目は、書かなければ既定値になります（[manifest.md](../specs/manifest.md#package)）。

```toml
[package]
name = "mygame"
version = "0.1.0"
cxx-std = "c++20"   # C のパッケージなら c-std = "c17"
```

ビルドの設定は `[build]` に書きます（[manifest.md](../specs/manifest.md#build)）。

```toml
[build]
warnings = "pedantic"             # default / all（既定）/ pedantic
warnings-as-errors = true         # CI で警告を止める
defines = ["GAME_DEBUG", "VERSION=3"]
include-dirs = ["third_party/include"]
links = ["d3d12", "dxgi"]         # システムライブラリは名前だけを書く
lib-dirs = ["third_party/lib"]
```

- どの項目も、cuno がコンパイラごとのフラグに置き換えます。同じ `Cuno.toml` が、MSVC でも Clang でも GCC でも同じ意味になります（[build.md](../specs/build.md#設定とフラグの対応)）。
- `links` にはライブラリの名前だけを書きます。`d3d12.lib` や `libm.so` のようなファイル名やパスはエラーになり、書くべき名前を示します（[manifest.md](../specs/manifest.md#build)）。
- `runtime`（C ランタイムの取り込み）、`exceptions`、`rtti` の選び方は [ゲーム開発向けの設定](game-development.md) にあります。

## 条件ごとに足す

OS、コンパイラ、プロファイルごとに、`[build]` へ設定を足せます。

```toml
[platform.windows.build]   # Windows 向けのビルドのときだけ
defines = ["NOMINMAX"]
links = ["d3d12", "dxgi"]

[platform.linux.build]
links = ["pthread"]

[build.msvc]               # MSVC のときだけ渡す生のフラグ
flags = ["/Zc:preprocessor"]

[profile.dev.build]        # dev プロファイルのときだけ
defines = ["GAME_DEBUG"]
```

- `[platform.<OS>.build]` と `[profile.<name>.build]` には、`[build]` と同じ項目を書けます。`<OS>` は `windows`、`linux`、`macos` です（[manifest.md](../specs/manifest.md#platformosbuild)）。
- `[build.<compiler>]` には、そのコンパイラにそのまま渡す `flags` だけを書けます。`<compiler>` は `msvc`、`clang`、`clang-cl`、`gcc` で、`clang` のフラグは Apple Clang にも渡ります。抽象化された設定で足りないときの逃げ道です（[manifest.md](../specs/manifest.md#buildcompiler)）。

重ねる順は `[build]`、`[platform.<OS>.build]`、`[build.<compiler>]`、`[profile.<name>.build]` です。後から重ねた設定は、項目の種類によって次のように効きます（[manifest.md](../specs/manifest.md#設定の重ね合わせ)）。

| 種類 | 項目 | 後の設定 |
|---|---|---|
| リスト | `defines`、`include-dirs`、`links`、`lib-dirs`、`link-flags`、`flags` | 足される |
| 1 つの値 | `warnings`、`warnings-as-errors`、`runtime`、`exceptions`、`rtti` | 置き換わる |

## 生のフラグを調べる

生のフラグを書く前に、cuno の設定で書けないかを確かめます。`-Werror` や `/WX` は `warnings-as-errors = true`、`/W4` や `-Wall` は `warnings`、例外や RTTI を切るフラグは `exceptions` と `rtti` で書けます。cuno の設定なら、どのコンパイラでも同じ意味のフラグになります。どの設定がどのフラグになるかは、[build.md](../specs/build.md#設定とフラグの対応) の表にあります。

cuno の設定にないものだけを、`[build.<compiler>]` の `flags` と `[build]` の `link-flags` に書きます。書けるフラグは、それぞれのコンパイラの説明書にあります。`link-flags` には、リンカのフラグをそのまま書きます。Clang と GCC では、cuno が 1 つずつ `-Xlinker` を付けて渡すので、`-Wl,` は要りません（[build.md](../specs/build.md#リンク)）。

| コンパイラ | コンパイラのフラグ | 警告 | リンカのフラグ（`link-flags`） |
|---|---|---|---|
| MSVC（`msvc`） | [コンパイラ オプション](https://learn.microsoft.com/ja-jp/cpp/build/reference/compiler-options-listed-by-category) | 同じページの「診断」 | [リンカー オプション](https://learn.microsoft.com/ja-jp/cpp/build/reference/linker-options) |
| clang-cl（`clang-cl`） | [clang-cl のオプション](https://clang.llvm.org/docs/UsersManual.html#clang-cl)（MSVC の形式に加えて、Clang 独自のもの） | [Clang の警告](https://clang.llvm.org/docs/DiagnosticsReference.html) | MSVC のリンカー オプション |
| Clang・Apple Clang（`clang`） | [Clang のコマンドライン](https://clang.llvm.org/docs/ClangCommandLineReference.html) | [Clang の警告](https://clang.llvm.org/docs/DiagnosticsReference.html) | Windows では MSVC のリンカー オプション、Linux では [GNU ld のオプション](https://sourceware.org/binutils/docs/ld/Options.html)、macOS では `man ld` |
| GCC（`gcc`） | [GCC のオプション](https://gcc.gnu.org/onlinedocs/gcc/Option-Summary.html) | [GCC の警告](https://gcc.gnu.org/onlinedocs/gcc/Warning-Options.html) | [GNU ld のオプション](https://sourceware.org/binutils/docs/ld/Options.html) |

## マシンごとの設定

コンパイラの場所や出力先など、人やマシンによって違う設定は `Cuno.toml` に書かず、`.cuno/config.toml` かユーザー単位の `config.toml` に書きます（[manifest.md](../specs/manifest.md#項目)）。

```toml
# .cuno/config.toml
[build]
target-dir = "out"              # 出力先（プロジェクトの中）
jobs = 8                        # 並列数

[toolchain]
compiler = "clang"              # このマシンで使うコンパイラ

[toolchain.paths]               # 自動で見つからないときだけ書く
clang = "C:/LLVM/bin/clang.exe"
clang-format = "C:/LLVM/bin/clang-format.exe"

[term]
color = "always"                # auto / always / never
```

同じ項目が複数の場所にあれば、次の順に上のものが使われます（[manifest.md](../specs/manifest.md#2-階層の設定)）。

1. コマンドの引数（`--compiler`、`--target-dir` など）
2. 環境変数（`CUNO_COMPILER`、`CUNO_TARGET_DIR`）
3. `.cuno/config.toml`
4. `Cuno.toml`
5. ユーザー単位の `config.toml`
6. 既定値

プロジェクトが `Cuno.toml` で決めたことは、個人の全体の設定より優先されます。このマシンのこのプロジェクトだけで変えたいときは、`.cuno/config.toml` に書きます。

- `.cuno/config.toml` と `Cuno.toml` に書く `target-dir` は、プロジェクトの中に限ります。外を指すとエラーになります。出力先をプロジェクトの外（速いディスクなど）に置くなら、ユーザー単位の `config.toml`、`CUNO_TARGET_DIR`、`--target-dir` のどれかで指定します（[build.md](../specs/build.md#出力先ディレクトリ)）。

- ユーザー単位の `[toolchain] compiler` は、`cuno toolchain default <コンパイラ>` でも書けます（[commands.md](../specs/commands.md#cuno-toolchain-default-コンパイラ)）。
- 環境変数は、値が空なら設定されていないものとして扱います。`CUNO_TARGET_DIR= cuno build` のように書けば、その実行だけ外せます。

## パスの書き方

設定ファイルに書いた相対パスは、そのファイルの場所から解決します。`Cuno.toml` と `.cuno/config.toml` ではプロジェクトのルート、ユーザー単位の `config.toml` では管理ディレクトリです（[manifest.md](../specs/manifest.md#プロジェクトの探し方とパスの基準)）。

Windows では、ドライブを書かずに `/` や `\` で始まるパス（`/inc`）と、ドライブの後に区切りがないパス（`C:inc`）はエラーになります。どちらも、そのときのドライブやカレントディレクトリで指す場所が変わるためです。

## 書き間違えたとき

- cuno が知らないキーは、警告を出して続けます。新しい cuno で足された項目を古い cuno が読んでも止まらないようにするためです（[manifest.md](../specs/manifest.md#未知のキー)）。
- 設定ファイルについての警告とエラーには、ファイルと行と列が付きます（`--> Cuno.toml:12:1`）。
- `cuno doctor` は、設定ファイルに誤りがあっても止まらずに、問題として示します（[commands.md](../specs/commands.md#cuno-doctor)）。

## 他人のプロジェクトをビルドする前に

ビルドは、プロジェクトに置かれた `Cuno.toml` と `.cuno/config.toml` を信用して実行します。`[build.<compiler>]` の生のフラグや `[toolchain.paths]` のツールで、任意のプログラムを実行させることもできます。他人のプロジェクトをビルドする前に、この 2 つを確かめてください（[manifest.md](../specs/manifest.md#プロジェクトの設定と信用)）。

`cuno fmt` だけは、プロジェクトの `[toolchain.paths]` を使わずに clang-format を選びます。他人の変更を読む前に整形を確かめても、プロジェクトの設定から何かが実行されることはありません。

## 予定

- 独自のプロファイル（`[profile.<name>]` の `inherits`）と、コマンドの別名（`[alias]`）: 予定（M9、[roadmap.md](../roadmap.md#m9-ide-連携とビルドの効率化)）。いまは、独自のプロファイルはエラーに、`[alias]` は警告を出して無視されます（[manifest.md](../specs/manifest.md#mvp-で実装する範囲)）。
- ビルドキャッシュ（`[build] cache`）、プリコンパイルヘッダ（`[build] precompiled-header`）、ユニティビルド（`[build] unity`）: 予定（M9、[roadmap.md](../roadmap.md#m9-ide-連携とビルドの効率化)）。いまは警告を出して無視されます。
- 複数のパッケージで設定と出力先を共有するワークスペース: 予定（M9、#516）。
- 複数のリポジトリで共通の設定を土台として受け継ぐ仕組み: 予定（M9、#497）。
- `[platform.android.build]` と `[platform.wasm.build]`、クロスコンパイルのための `[target.<ビルド対象環境>]`: 予定（時期未定、#619）。`[platform.android.build]` と `[platform.wasm.build]` はいまも書けますが、その OS 向けにはまだビルドできないので、効く場面はありません。
