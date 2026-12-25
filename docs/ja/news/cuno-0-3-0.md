# cuno 0.3.0

*2026-12-01 · リリース*

![cuno 0.3.0](../../../assets/news/thumbnail.svg)

自分で書いたライブラリを、ほかのプロジェクトからも気軽に使いたくありませんか？ 0.3.0 でできるようになりました！

0.2.0 のときに「次はライブラリ」とお話ししましたが、それがこのリリースです。cuno のパッケージは**ライブラリ**にもなれるようになり、**ほかのパッケージに依存**できるようになりました。依存先は、手元のディレクトリでも、Git でも、URL でも構いません。

C/C++ で何かを作るとき、いちばん手間がかかるのは、ライブラリを足すところだと思っています。ソースを取ってきて、ビルドのしかたを調べて、インクルードパスとライブラリのパスを通して、バージョンをそろえて……。0.3.0 は、その手間を `cuno add` の 1 行にするための土台です。

## ライブラリを作る

`cuno new --lib` で、ライブラリのパッケージができます。すでにあるディレクトリなら `cuno init --lib` です。

```sh
cuno new --lib mathlib
```

<video src="../../../assets/news/cuno-0-3-0/new-lib.webm" autoplay loop muted playsinline></video>

作られるファイルは、次のとおりです。`main` は作りません。

| ファイル | 中身 |
|---|---|
| `Cuno.toml` | `[package]` と、`[lib]` の `kind = "static"` |
| `include/mathlib/mathlib.h` | 公開する関数の宣言（`<NAME>_API` 付き） |
| `src/mathlib.cpp`（C は `.c`） | その実装と、ソースの中のテスト |
| `tests/mathlib.cpp`（C は `.c`） | 公開ヘッダーだけを `#include <mathlib/mathlib.h>` で読んで呼ぶテスト |
| `.gitignore` | `cuno new` と同じ |

作った直後から、どのコンパイラでも `cuno build`、`cuno fmt --check`、`cuno lint`、`cuno test` が警告なしで通ります。名前が C や C++ のキーワード（`int`、`class`）、`std`、`main`、`cuno` で始まるものなど、生成するコードが壊れる名前は、何も作らずにエラーにします。

### `[lib]`

```toml
[package]
name = "mathlib"
version = "0.1.0"
lang = "c++"
edition = "c++20"

[lib]
kind = "static"
```

| 項目 | 既定 | 受け付ける値 |
|---|---|---|
| `kind` | `"static"` | `"static"`、`"shared"`、`"header-only"` |
| `public-headers` | `["include"]` | 公開ヘッダーのディレクトリの配列（パッケージのルートからの相対パス） |

- `static`：静的ライブラリ。使う側の実行ファイルに取り込まれます。
- `shared`：共有ライブラリ（Windows では `.dll` と、リンクに使う import ライブラリ）。実行するときに読み込まれます。
- `header-only`：ヘッダーだけのライブラリ。コンパイルしてできるものはありません。`src/` に本体のソースがあるとエラーにします。

`[lib]` だけを書けば、すべて既定の値になります。`public-headers` には、パッケージの下のディレクトリを書きます。ルートそのものや、ルートの外は書けません。`sources` は名前だけ決めてあって、0.3.0 ではまだ書けません。

ライブラリの中身は、パッケージの本体（入口のファイル以外の `src/` のソース）です。同じパッケージの実行ファイルとテストは、これまでどおり本体のオブジェクトを直接リンクします。ライブラリは、それに依存する別のパッケージのために作ります。

### できるファイルと、作る道具

| | MSVC | clang-cl | clang | GCC |
|---|---|---|---|---|
| `static` を作る道具 | `lib.exe` | `llvm-lib` | `llvm-lib` | `ar` |
| `static` のファイル | `<名前>.lib` | `<名前>.lib` | `<名前>.lib` | `lib<名前>.a` |
| `shared` のファイル | `<名前>.dll` と import `<名前>.lib` | 同じ | 同じ | `<名前>.dll` と import `lib<名前>.dll.a` |

道具は、選んだコンパイラと同じディレクトリのものを使います。静的ライブラリと import ライブラリは `target/<プロファイル>/lib/` に、DLL は実行ファイルと同じ `target/<プロファイル>/` に置きます。DLL が実行ファイルの隣に来るので、そのまま `cuno run` できます。

### 公開する関数：`<NAME>_API`

外に見せる関数や変数には、cuno が用意する `<NAME>_API` マクロを付けます。`<NAME>` は、パッケージ名を大文字にし、`-` を `_` にしたものです（`my-lib` なら `MY_LIB_API`）。

```cpp
#pragma once

namespace mathlib {

MATHLIB_API int add(int a, int b);

} // namespace mathlib
```

cuno は、このマクロの中身を場面ごとに切り替えます。`__declspec(dllexport)` と `__declspec(dllimport)` を自分で書いて、`#ifdef` で切り替える必要はありません。

| 場面 | `<NAME>_API` の中身 |
|---|---|
| `shared` のライブラリ自身をコンパイルするとき | `__declspec(dllexport)` |
| `shared` のライブラリを使う側をコンパイルするとき | `__declspec(dllimport)` |
| `static` と `header-only` | 空 |

`kind` を書き換えるだけで、ソースはそのままです。`defines` に `<NAME>_API` を自分で書くと、cuno が定義するものとぶつかるのでエラーにします。

`shared` のライブラリが何も公開していない（`<NAME>_API` を付けた宣言がない）と、MSVC は import ライブラリを作りません。cuno はそれを、「何も公開していないので `<NAME>_API` を付けてください」と案内するリンクの失敗にします。

## ライブラリを使う

ライブラリを使う側では、`cuno add` で依存を足します。

```sh
cuno add --path ../mathlib
```

<video src="../../../assets/news/cuno-0-3-0/add-path.webm" autoplay loop muted playsinline></video>

`Cuno.toml` に `[dependencies]` が書かれ、使うものが `Cuno.lock` に記録されます。あとは、いつもどおり `#include <mathlib/mathlib.h>` と書いて `cuno run` するだけです。

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-3-0/run.webm" autoplay loop muted playsinline></video>

依存の関係は `cuno tree` で見られます。

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-3-0/tree.webm" autoplay loop muted playsinline></video>

## `[dependencies]` の書き方

依存は、手元のディレクトリ、Git、URL のどれからでも使えます。

```toml
[dependencies]
local = { path = "../local" }                                            # 手元のパッケージ
fmt = { git = "https://github.com/example/fmt.git", tag = "v1.2.0" }    # Git
mylib = { url = "https://example.com/mylib-1.0.zip" }                   # 圧縮ファイル
geom = { git = "https://github.com/example/geom.git", version = "0.3" } # バージョンの条件付き
```

| 項目 | 受け付ける値 |
|---|---|
| `path` | 手元のパッケージのパス。この `Cuno.toml` のディレクトリからの相対パスか、絶対パス |
| `git` | Git のリポジトリの URL |
| `tag` / `rev` / `branch` | `git` で取り出すもの。どれか 1 つ（`rev` はコミット）。なければリモートの既定のブランチ |
| `url` | `.zip` か `.tar.gz` の URL。`https://` か `file://` だけ |
| `version` | 取ってきたパッケージのバージョンが満たすべき条件（`"0.3"` は 0.3 以上 0.4 未満） |

- 取得元（`git`、`url`、`path`）は、どれか 1 つだけ書きます。
- キーの名前は、取ってきたパッケージの `[package] name` と同じにします。違えばエラーです。
- 依存のパッケージは `[lib]` を持っていなければなりません。依存の実行ファイルとテストは、ビルドしません。
- `version` の書き方は Cargo と同じで、`path` の依存にも確かめます。
- `link`、`features`、`system` のキーと、取得元を書かずに `version` だけで書く依存は、次のバージョン（レシピインデックス）のためのもので、0.3.0 ではまだ書けません。

### 依存はどうビルドされるか

依存のパッケージは、使う側と同じビルドで、同じ出力先の中にビルドされます。依存の依存から順にビルドします。

| 設定 | どこから取るか |
|---|---|
| `lang`、`edition`、`defines`、`include-dirs`、`warnings`、`warnings-as-errors`、`flags`、`links`、`lib-dirs`、`link-flags`、`[lib]` | 依存自身の `Cuno.toml` |
| コンパイラ、プロファイル（`opt-level`、`debug-info`、`debug-assertions`、`lto`）、`runtime`、`exceptions`、`rtti` | 使う側（ルート） |

- ルートの `defines` や `include-dirs` は、依存には渡しません。
- 依存がルートと違う `runtime`、`exceptions`、`rtti` を書いていれば、ルートの値で上書きしたことを警告します。
- 使う側のインクルードパスには、依存の公開ヘッダーのディレクトリが加わります（依存の `src/` は加わりません）。
- C++ のコードを含む静的ライブラリの依存を使うときは、C だけのパッケージでも C++ のランタイムと一緒にリンクします。
- `compile_commands.json`、`cuno lint`、`cuno doctor` も、ビルドと同じ依存のインクルードパスと定義を使います。依存のソースは、`cuno fmt` と `cuno lint` の対象になりません。

ライブラリのバージョンは、**依存の関係全体で 1 つのライブラリにつき 1 つ**にそろえます。C/C++ では、同じライブラリの 2 つのバージョンを一緒にリンクするとシンボルがぶつかるからです。同じ名前の依存が違う取得元や違うコミットを指していれば、どのパッケージが何を求めているかを示してエラーにします。

### `Cuno.lock`

`Cuno.lock` は、`Cuno.toml` の隣に cuno が書くファイルです。**Git にコミットしてください。** どのマシンでも、いつビルドしても、同じものが使われます。

```toml
# This file is generated by cuno. Do not edit it by hand.
version = 1

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["fmt", "mylib"]

[[package]]
name = "fmt"
version = "1.2.0"
git = "https://github.com/example/fmt.git"
tag = "v1.2.0"
commit = "4b825dc642cb6eb9a060e54bf8d69288fbee4904"

[[package]]
name = "mylib"
version = "1.0.0"
dependencies = ["fmt"]
url = "https://example.com/mylib-1.0.zip"
sha256 = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
```

- Git の依存は、取ってきたコミットを記録します。tag やブランチが動いても、`Cuno.lock` を書き換えない限り、記録したコミットを使い続けます。
- URL の依存は、取ってきた圧縮ファイルの SHA-256 を記録し、次からはその値と照らし合わせます。中身が変わっていれば、`cuno update <名前>` を案内するエラーにします。**ハッシュ値を自分で調べて書く必要は、もうありません。**
- `path` の依存は、パスだけを記録します（中身の変更は、ビルドがソースとして追いかけます）。

`Cuno.toml` の依存の書き方が `Cuno.lock` の記録と同じなら、記録どおりのものを使います。書き方を変えた依存や、新しく足した依存だけを取ってきて、`Cuno.lock` を書き換えます。そのときは `Locking`（消したものは `Removing`）と表示します。

### どこに取ってくるか

取ってきたソースは、cuno home の `sources/` に置き、すべてのプロジェクトで共有します。

- Git の依存は、マシンにある `git` で取ってきます。認証、プロキシ、証明書は、git の設定のとおりです。認証の入力を求めて止まることはなく、入力が要るときは取得の失敗になります。
- URL の依存は `curl` で取ってきて、Windows の `tar` で展開します。展開したファイルの時刻は、展開した時刻にします。
- 取ってきたソースは書き換えません。Git のファイルは、利用者の改行の設定によらず、コミットされたとおりに取り出します。

## 依存を扱うコマンド

| コマンド | すること |
|---|---|
| `cuno add` | 依存を足して、取ってきて、`Cuno.lock` に記録する |
| `cuno remove <名前>...` | 依存を外して、`Cuno.lock` を合わせる |
| `cuno update [名前]` | 記録を使わずに取ってき直して、`Cuno.lock` を新しくする |
| `cuno tree` | 依存の関係を表示する |
| `cuno fetch` | 依存を取ってきて `Cuno.lock` を書く（ビルドはしない） |

### `cuno add`

| オプション | 意味 |
|---|---|
| `--path <パス>` | 手元のパッケージから |
| `--git <URL>` | Git のリポジトリから |
| `--tag <tag>` / `--rev <コミット>` / `--branch <ブランチ>` | `--git` で取り出すもの（どれか 1 つ） |
| `--url <URL>` | 圧縮ファイルから |
| `--version <条件>` | バージョンの条件を書き添える |
| `--offline` | ネットワークを使わない |

- `--path`、`--git`、`--url` のどれか 1 つが要ります。
- 依存の名前は、取ってきたパッケージの名前で決まります。
- 同じ名前の依存がすでにあれば、取得元のキーだけを置き換えます（`Replacing` と表示します）。
- `Cuno.toml` のほかの行、コメント、並び、改行コードはそのまま残します。
- 取得や解決に失敗したら、`Cuno.toml` も `Cuno.lock` も書き換えません。

### `cuno update`

名前を書かなければすべての依存を、書けばその依存と、そこからたどれる依存を、取ってき直します。tag やブランチの今のコミット、URL の今の中身を記録し、変わったものを `Updating <名前> <前> -> <新しい記録>` と表示します。

### `cuno tree`

```
app v0.1.0
├── fmt v1.2.0 (git https://github.com/example/fmt.git#4b825dc642cb)
└── mylib v1.0.0 (url https://example.com/mylib-1.0.zip)
    └── fmt v1.2.0 (*)
```

2 回目に出てくるパッケージには `(*)` を付けて、その先を省きます。

### CI とオフラインのためのオプション

ビルドのコマンド（`build`、`run`、`check`、`test`）と、`lint`、`fetch`、`tree` に、次のオプションが加わりました。

- `--locked`：`Cuno.lock` を書き換える必要があればエラーにします。CI で、記録と違うものを黙って使わないために使います。
- `--offline`：ネットワークを使いません。cuno home にないものが要ればエラーにします。

## 安全のために

依存を取ってくるということは、ほかの人が書いたものを手元で扱うということです。このリリースでは、その備えも固めました。

- コンパイラやリンカー、clang-tidy の出力、`Cuno.toml` の値に入った制御文字は、エスケープして（`\x1b` のように）表示します。プロジェクトが端末の表示を書き換えることはできません。色は、cuno が色を頼んだコンパイラからだけ通します。
- `compile_commands.json`、ビルドの記録、手順が表示したものは、新しいファイルに書いてから名前を変えます。プロジェクトが出力先に置いたリンクを通して、別の場所に書き込まされることはありません。
- 取ってきたパッケージの `Cuno.toml` は、`file://` の URL や手元のパスを指す Git の依存を書けません。取ってきたパッケージが、あなたのマシンのファイルを読みに行かせることはできません。
- ダウンロードに使う curl は `.curlrc` を読まず、`install.ps1` は止まってしまったダウンロードをあきらめます。

## そのほかの変更

- `cuno init` は、ビルドと同じ方法で `src/` を読みます。`src/` が別のパッケージだったり、読めないディレクトリを含んでいたりすれば、止めます。
- `links` にパス（`/` か `\` を含むもの）を書くとエラーにします。ライブラリのあるディレクトリは `lib-dirs` に書きます。

## これから

次のバージョンでは、cuno の形式ではない、すでにある有名なライブラリを `cuno add` だけで使えるようにします。

- **レシピインデックス**：SDL3 や FFmpeg のようなライブラリのビルドのしかた（レシピ）を集めて、`cuno add sdl3` の 1 行で足せるようにします。
- **既存のビルドシステムを裏で呼ぶ**：レシピに従って、CMake などを cuno が裏で動かします。
- **`cuno vendor`**：依存のソースをプロジェクトの中に置いて、オフラインでもビルドできるようにします。
- **カスタムルール**：シェーダーのコンパイルのような、ソースから何かを作る手順を `Cuno.toml` に書けるようにします。

目標は、SDL3 を使ったプロジェクトを `cuno add sdl3` と `cuno run` だけで動かすことです。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.2.0...v0.3.0)から、すべてのコミットと、そこにつながる PR をたどれます。
