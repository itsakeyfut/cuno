# cuno 0.2.0

*2026-11-29 · リリース*

![cuno 0.2.0](../../../assets/news/thumbnail.svg)

MSVC や clang だけでなく、GCC でも cuno を使いたくありませんか？ 0.2.0 から使えます！ 0.1.0 からわずか 3 日ですが、大きな一歩です。

このリリースで、**GCC** が MSVC、clang、clang-cl の仲間に加わりました。そして cuno は、**自分自身をインストールし、更新し、取り除ける**ようになりました。

この記事では、0.1.0 から変わったことを、ひとつずつ詳しく紹介します。0.1.0 からあることは [0.1.0 の記事](cuno-0-1-0.md) にあります。

## GCC がやってきた

cuno は最初から「主要なコンパイラを、どれも同じように扱う」ことを大事にしてきました。0.1.0 では Windows の MSVC と LLVM から始めましたが、GCC が抜けたままでは、その約束を果たしたとは言えません。

0.2.0 では、Windows の MinGW-w64（UCRT64）の GCC を見つけて、`--compiler gcc` で選べます。

```sh
cuno run --compiler gcc
```

<video src="../../../assets/news/cuno-0-2-0/run-gcc.webm" autoplay loop muted playsinline></video>

`cuno build`、`run`、`check`、`test`、`lint`、`doctor` のどれも、GCC でそのまま動きます。プロジェクトのパスに日本語のような ASCII 以外の文字が入っていても大丈夫です。MSVC のツールセットを使わないので、Visual Studio がなくても使えます。

### GCC を入れる

[MSYS2](https://www.msys2.org/) を入れて、MSYS2 のシェルで UCRT64 の GCC を入れます。

```sh
pacman -S mingw-w64-ucrt-x86_64-gcc
```

- 必要なのは GCC 10 以降です。`edition = "c++23"` を使うなら GCC 11 以降が要ります。
- cuno は GCC を、`[toolchain.paths] gcc` に書いた場所、`PATH`、MSYS2 の標準の場所（`C:\msys64\ucrt64\bin`、`C:\msys64\mingw64\bin`）の順に探し、使えるもののうちいちばん新しいものを選びます。
- C ランタイムが UCRT の GCC だけを使います。MSYS2 の mingw64 のような MSVCRT の GCC しか見つからないときは、エラーにして UCRT64 の GCC を入れるよう案内します。
- `g++` は、使う `gcc` と同じディレクトリのものを使います。

### 設定と GCC のフラグ

`Cuno.toml` の設定は、GCC にも同じように効きます。0.1.0 の記事の表に、GCC の列が加わります。

| 設定 | GCC |
|---|---|
| `edition` `c++17` / `c++20` / `c++23` | `-std=c++17` / `-std=c++20` / `-std=c++23`（GCC 11 以上） |
| `edition` `c11` / `c17` / `c23` | `-std=c11` / `-std=c17` / `-std=c2x` |
| `warnings` `default` / `all` / `pedantic` | なし / `-Wall -Wextra` / `-Wall -Wextra -Wpedantic` |
| `warnings-as-errors = true` | `-Werror` |
| `defines` | `-D<定義>` |
| `include-dirs` | `-I<パス>` |
| `exceptions = false` | `-fno-exceptions` |
| `rtti = false` | `-fno-rtti` |
| `opt-level` `0` / `1` / `2` / `3` / `"s"` | `-O0` / `-O1` / `-O2` / `-O3` / `-Os` |
| `debug-info = true` | `-g` |
| `debug-assertions = false` | `-DNDEBUG` |
| `lto = true` | `-flto -ffat-lto-objects`（リンクは `-flto=auto`） |
| `links` | `-l<名前>` |
| `lib-dirs` | `-L<パス>` |
| `subsystem = "console"` / `"windows"` | `-mconsole` / `-mwindows` |
| `link-flags` | ひとつずつ `-Xlinker <フラグ>` として最後に |

`runtime` だけは、GCC では少し違います。MinGW の GCC のランタイム（libgcc と libstdc++、winpthread）は、`dynamic` でも `static` でも実行ファイルに取り込みます。できた実行ファイルは、MinGW の DLL を隣に置かなくても動きます。C ランタイム（UCRT）は Windows に入っているものを使います。

GCC のフラグの詳しい意味は、GCC のドキュメントにあります。

- [警告のオプション（-Wall、-Wextra、-Wpedantic、-Werror）](https://gcc.gnu.org/onlinedocs/gcc/Warning-Options.html)
- [C の方言（-std）](https://gcc.gnu.org/onlinedocs/gcc/C-Dialect-Options.html)、[C++ の方言（-std、-fno-rtti）](https://gcc.gnu.org/onlinedocs/gcc/C_002b_002b-Dialect-Options.html)
- [最適化（-O、-flto）](https://gcc.gnu.org/onlinedocs/gcc/Optimize-Options.html)、[デバッグ情報（-g）](https://gcc.gnu.org/onlinedocs/gcc/Debugging-Options.html)
- [プリプロセッサ（-D）](https://gcc.gnu.org/onlinedocs/gcc/Preprocessor-Options.html)、[ディレクトリ（-I、-L）](https://gcc.gnu.org/onlinedocs/gcc/Directory-Options.html)、[リンク（-l、-static-libgcc）](https://gcc.gnu.org/onlinedocs/gcc/Link-Options.html)
- [Windows 向けのオプション（-mconsole、-mwindows）](https://gcc.gnu.org/onlinedocs/gcc/x86-Windows-Options.html)
- [コード生成（-fno-exceptions）](https://gcc.gnu.org/onlinedocs/gcc/Code-Gen-Options.html)

`[toolchain] compiler`、`--compiler`、`CUNO_COMPILER` には `"gcc"` を、`[toolchain.version]` と `[build.<コンパイラ>]` には `gcc` を書けるようになりました。

```toml
[toolchain.version]
gcc = ">=13"

[build.gcc]
flags = ["-Wshadow"]
```

## どのコンパイラを使うか：`cuno toolchain`

`cuno toolchain list` で、cuno が見つけたコンパイラとツールを一覧にできます。

```sh
cuno toolchain list
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-list.webm" autoplay loop muted playsinline></video>

- 種類ごとに 1 行（`msvc`、`clang`、`clang-cl`、`gcc`、`clang-format`、`clang-tidy` の順）で、その種類を選んだときに使われるもののバージョンと場所を出します。
- 選ばれるコンパイラの行には `(selected: <理由>)` が付きます。理由は、`CUNO_COMPILER`、どの設定ファイルで選んだか、または `automatic selection`（自動で選んだ）です。
- 見つからなければ `not found`、見つかったけれど使えなければ `not usable: <理由>` と出ます。
- プロジェクトの外でも使えます。何も見つからなくても、一覧を出せれば終了コードは 0 です。

ふだん使うコンパイラは、`cuno toolchain default <コンパイラ>` で決めておけます。

```sh
cuno toolchain default clang
```

<video src="../../../assets/news/cuno-0-2-0/toolchain-default.webm" autoplay loop muted playsinline></video>

- ユーザーの `~/.cuno/config.toml` の `[toolchain] compiler` だけを書き換えます。ファイルのほかの行やコメントはそのまま残します。
- プロジェクトの設定（`Cuno.toml` や `.cuno/config.toml`）が別のコンパイラを選んでいる場所では、書いたうえで、そちらが使われることを警告します。
- そのコンパイラがこのマシンで見つからないときも、書いたうえで、入れ方を添えて警告します。

## 設定ファイルは `Cuno.toml` に

プロジェクトの設定ファイルの名前を `Cuno.toml` に変えました。`Cargo.toml` と同じく、大文字から始まる名前です。

- Windows では、ファイルシステムが大文字と小文字を区別しないので、これまでの `cuno.toml` もそのまま読めます。
- 大文字と小文字を区別するファイルシステムでは、`Cuno.toml` がなく `cuno.toml` のような名前だけがあると、そこでプロジェクトを探すのをやめて、名前を直すよう案内するエラーにします。さらに上のディレクトリにある別のプロジェクトを、黙って使ってしまわないためです。
- 生成するロックファイルの名前も `Cuno.lock` です。

## 今あるディレクトリを、そのまま cuno に：`cuno init`

`cuno init [パス]` で、すでにあるディレクトリを cuno のパッケージにできます（パスを書かなければ、今いるディレクトリです）。

```sh
cuno init
```

<video src="../../../assets/news/cuno-0-2-0/init.webm" autoplay loop muted playsinline></video>

オプションは `cuno new` と同じ（`--lang`、`--edition`、`--name`、`--vcs`）です。何を書くかは、ディレクトリの中身で決まります。

| ディレクトリの中 | 書くもの |
|---|---|
| `src/` に実行ファイルの入口（`src/main.*` か `src/bin/` の直下のソース）がある | `Cuno.toml` だけ |
| C/C++ のソースが 1 つもない | `Cuno.toml` と、`cuno new` と同じ `src/main.*`、`src/calc.*` |
| ソースはあるが、`src/` の外にだけある、または `src/` に入口がない | 何も書かずにエラー（どこに何を置けばよいかを案内します） |

- 言語は、`--lang` と `--edition` がなければ、`src/` のソースから決めます。C++ のソースが 1 つでもあれば C++、`.c` だけなら C です。
- **今あるファイルは上書きしません。** 書くファイルがすでにあれば、何も書かずにエラーにします。
- `.gitignore` だけは例外で、すでにあれば、足りない行（`target/` など）を末尾に足します。
- `Cuno.toml` がすでにあるディレクトリでは、エラーになります。

## cuno をコマンド 1 つで

cuno のインストールは、PowerShell の 1 行で済むようになりました。

```powershell
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

インストーラーは、次のことをします。

1. 最新のリリースを調べて、zip と `.sha256` をダウンロードし、SHA-256 を照らし合わせます。合わなければ、何も置かずに止まります。
2. `cuno.exe` を `%USERPROFILE%\.cuno\bin` に置きます。`CUNO_HOME` を設定しておけば、`<CUNO_HOME>\bin` に置きます。
3. そのフォルダーを、ユーザーの `PATH` の末尾に足します。新しく開いたターミナルで `cuno` が使えます。

保存した `install.ps1` を実行するときは、引数も渡せます。

- `-Version <x.y.z>`：入れるバージョンを選びます。リリース候補（`x.y.z-rc.n`）も選べます。
- `-Releases <URL>`：リリースを取ってくる場所を変えます（社内のミラーなど）。`https://` か `file://` だけを受け付けます。

一度入れてしまえば、あとは cuno 自身が面倒を見ます。

### `cuno self update`

```sh
cuno self update
```

- 最新のリリースを調べて、今の cuno より新しければ、zip と `.sha256` をダウンロードして照らし合わせ、`cuno.exe` を置き換えます。
- 今の cuno が最新なら `Unchanged cuno 0.2.0 is the latest release` と表示して、何もしません。古いバージョンに戻すことはしません。
- `cargo install` で入れた cuno は更新しません。`cargo install --locked cuno` をもう一度実行するよう案内します。

```
 Downloading cuno 0.2.0
     Updated cuno 0.1.0 -> 0.2.0
```

### `cuno self uninstall`

```sh
cuno self uninstall
```

- cuno の管理ディレクトリ（`~/.cuno`。設定や展開した同梱ヘッダーが入っています）と、インストーラーで入れたなら `PATH` の項目も消します。プロジェクトの中のもの（`.cuno/`、`target/`）には触れません。
- 消す前に、消すものを並べて `Continue? [y/N]` と聞きます。`-y`（`--yes`）を付ければ聞きません。
- 管理ディレクトリがドライブのルートやホームディレクトリそのものを指しているときや、リンクになっているときは、何も消さずにエラーにします。

### リリース候補

リリースの前には、リリース候補（`x.y.z-rc.n`）を GitHub のプレリリースとして出すことにしました。インストーラーの `-Version` で指定すれば試せます。ふだんの 1 行のインストールや `cuno self update` は、リリース候補を入れません。

## そのほかの変更

- **`cuno new` のサンプル**：出力を言語の規格に合わせます。C++17 と C++20 は `std::cout`、C++23 は `std::println`、C は `printf` です。

  ```cpp
  #include <print>

  #include "calc.h"

  int main() {
      std::println("1 + 2 = {}", add(1, 2));
      return 0;
  }
  ```

- **`cuno lint`** は、ビルドのコマンドと同じく `--target-dir` と `-j` を受け付けます（`--target` は予約で、指定するとエラーです）。
- **`cuno fmt`** は、プロジェクトの `.cuno/config.toml` の `[toolchain.paths]` に書かれた clang-format を動かしません。ユーザーの設定と自動で見つけたものだけを使います。他人のリポジトリを整形して確かめるだけで、そのリポジトリが用意したプログラムが動くことがないようにするためです。プロジェクトが別の clang-format を書いていれば、警告します。
- **長すぎるパス**：Windows が扱えない長さ（259 文字を超える）のパスにビルドしようとすると、何もコンパイルする前に止めて、短いパスの出力先を使うよう案内します。コンパイラによって途中で違う形で失敗していたのを、どのコンパイラでも同じ形にしました。
- `\\?\` で始まる出力先のパスも使えます。
- パッケージの中に別のパッケージ（`Cuno.toml` のあるディレクトリ）があれば、`build`、`fmt`、`lint` のどれでも、その中を別のパッケージとして扱います。
- 1 つの翻訳単位の中で、同じ場所から 2 回登録されたテストはエラーにします。
- エラーの中に引用するツールの出力は、同じ決まりで数行に切ります。

## ガイドが増えました

ドキュメントにガイドを加えました。

- **コンパイラごとのガイド**：MSVC、Clang、GCC の入れ方と、それぞれの違い
- **ほかのツールからの移行**：CMake や Visual Studio、ctest、clang-format でしていたことを、cuno でどうするか
- **ゲーム開発向けの設定**：例外や RTTI を切る、C ランタイムを取り込むなど、ゲームでよく選ぶ設定

サンプルのプロジェクト（`examples/`）も増やし、C と C++ に分けました。どれも CI の上で、すべてのコンパイラでビルドして動かしています。

## アップグレードするときにすること

0.1.0 から 0.2.0 に上げるときに、することです。

- **設定ファイルの名前を `Cuno.toml` に変えます。** Windows では `cuno.toml` のままでも動きますが、Linux や macOS に持っていく日に備えて、変えておくことを勧めます。

  ```sh
  git mv cuno.toml Cuno.toml
  ```

- **Cargo で入れた人は `--locked` を付けます。** cuno をテストしたときと同じ依存のバージョンで入るようにするためです。

  ```sh
  cargo install --locked cuno
  ```

- 0.1.0 を zip から手で入れた人は、上の PowerShell の 1 行で入れ直すと、次からは `cuno self update` で更新できます。

## これから

次のバージョンでは、いよいよライブラリを扱えるようにします。

- **ライブラリのプロジェクト**：`[lib]` と `cuno new --lib` で、static、shared、header-only のライブラリを作れるようにします。
- **依存ライブラリ**：`[dependencies]` に Git や URL で依存を書き、`cuno add`、`remove`、`update`、`tree`、`fetch` で扱えるようにします。
- **`Cuno.lock`**：ハッシュ値を自分で調べなくても、cuno が取ってきて記録します。いつビルドしても、同じバージョンが使われます。

C/C++ でいちばん面倒な「ライブラリを足す」を、`cuno add` の 1 行にするのが目標です。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.1.0...v0.2.0)から、すべてのコミットと、そこにつながる PR をたどれます。
