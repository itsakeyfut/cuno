# cuno 0.3.0

*2026-12-01 · リリース*

![cuno 0.3.0](../../../assets/news/thumbnail.svg)

自分で書いたライブラリを、ほかのプロジェクトからも気軽に使いたくありませんか？ 0.3.0 でできるようになりました！

0.2.0 のときに「次はライブラリ」とお話ししましたが、それがこのリリースです。cuno のパッケージは**ライブラリ**にもなれるようになり、**ほかのパッケージに依存**できるようになりました。依存先は、手元のディレクトリでも、Git でも、URL でも構いません。

C/C++ で何かを作るとき、いちばん手間がかかるのは、ライブラリを足すところだと思っています。ソースを取ってきて、ビルドのしかたを調べて、インクルードパスとライブラリのパスを通して、バージョンをそろえて……。0.3.0 は、その手間を `cuno add` の 1 行にするための土台です。

## ライブラリを作る

`cuno new --lib` で、ライブラリのパッケージができます。

```sh
cuno new --lib mathlib
```

<video src="../../../assets/news/cuno-0-3-0/new-lib.webm" autoplay loop muted playsinline></video>

できるパッケージには、公開するヘッダー（`include/mathlib/mathlib.h`）と、その実装と、テストが入っています。`Cuno.toml` には `[lib]` が加わります。

```toml
[package]
name = "mathlib"
version = "0.1.0"
lang = "c++"
edition = "c++20"

[lib]
kind = "static"
```

`kind` を `"shared"` にすれば、共有ライブラリ（Windows なら DLL）になります。外に見せる関数には、cuno が用意する `<NAME>_API` マクロを付けます。

```cpp
#pragma once

namespace mathlib {

MATHLIB_API int add(int a, int b);

} // namespace mathlib
```

`__declspec(dllexport)` を自分で書いたり、`#ifdef` で切り替えたりする必要はありません。`shared` のときは cuno がマクロを `__declspec(dllexport)` にし、`static` のときは空にします。`kind` を書き換えるだけで、ソースはそのままです。すでにあるディレクトリをライブラリにするなら `cuno init --lib` も使えます。

## ライブラリを使う

ライブラリを使う側では、`cuno add` で依存を足します。

```sh
cuno add --path ../mathlib
```

<video src="../../../assets/news/cuno-0-3-0/add-path.webm" autoplay loop muted playsinline></video>

`Cuno.toml` に `[dependencies]` が書かれ、使うバージョンが `Cuno.lock` に記録されます。あとは、いつもどおり `#include <mathlib/mathlib.h>` と書いて `cuno run` するだけです。依存のパッケージは、使う側と一緒にビルドされます。

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-3-0/run.webm" autoplay loop muted playsinline></video>

依存の関係は `cuno tree` で見られます。

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-3-0/tree.webm" autoplay loop muted playsinline></video>

## Git と URL から

依存先は、手元のディレクトリだけではありません。

```toml
[dependencies]
mathlib = { path = "../mathlib" }                                       # 手元のディレクトリ
fmt = { git = "https://github.com/example/fmt.git", tag = "v1.2.0" }    # Git
mylib = { url = "https://example.com/mylib-1.0.zip" }                   # 圧縮ファイル
```

Git の依存は、取ってきたコミットが `Cuno.lock` に記録されます。URL の依存は、取ってきたファイルの SHA-256 が記録され、次からはそのハッシュ値と照らし合わせて確かめます。**ハッシュ値を自分で調べて書く必要は、もうありません。** `Cuno.lock` をコミットしておけば、どのマシンでも、いつビルドしても、同じものが使われます。

依存を扱うコマンドも、ひととおりそろえました。

- `cuno add`：依存を足す
- `cuno remove`：依存を外す
- `cuno update`：`Cuno.lock` を新しくする
- `cuno tree`：依存の関係を見る
- `cuno fetch`：依存を先に取ってくる（`--offline` でネットワークを使わずにビルドする前に）

## 安全のために

依存を取ってくるということは、ほかの人が書いたものを手元で扱うということです。このリリースでは、その備えも固めました。

- コンパイラやリンカー、clang-tidy の出力、`Cuno.toml` の値に入った制御文字は、エスケープして（`\x1b` のように）表示します。プロジェクトが端末の表示を書き換えることはできません。
- `compile_commands.json` や、ビルドの記録は、新しいファイルに書いてから名前を変えます。プロジェクトが出力先に置いたリンクを通して、別の場所に書き込まされることはありません。
- ダウンロードに使う curl は `.curlrc` を読まず、`install.ps1` は止まってしまったダウンロードをあきらめます。

## これから

次のバージョンでは、cuno の形式ではない、すでにある有名なライブラリを `cuno add` だけで使えるようにします。

- **レシピインデックス**：SDL3 や FFmpeg のようなライブラリのビルドのしかた（レシピ）を集めて、`cuno add sdl3` の 1 行で足せるようにします。
- **既存のビルドシステムを裏で呼ぶ**：レシピに従って、CMake などを cuno が裏で動かします。
- **`cuno vendor`**：依存のソースをプロジェクトの中に置いて、オフラインでもビルドできるようにします。
- **カスタムルール**：シェーダーのコンパイルのような、ソースから何かを作る手順を `Cuno.toml` に書けるようにします。

目標は、SDL3 を使ったプロジェクトを `cuno add sdl3` と `cuno run` だけで動かすことです。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.2.0...v0.3.0)から、すべてのコミットと、そこにつながる PR をたどれます。
