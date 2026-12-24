# cuno 0.4.0

*2026-12-06 · リリース*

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

`cuno add sdl3` が動くのは、cuno に**レシピインデックス**が入っているからです。レシピには、そのライブラリをどこから取ってきて、どうビルドするかが書いてあります。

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

取ってきたソースは、レシピの SHA-256 で確かめてからビルドします。`Cuno.toml` に書くのは名前とバージョンだけで、取得元の URL もビルドのしかたも書く必要はありません。

0.4.0 のレシピは、SDL3 と Vulkan SDK の 2 つです。これから少しずつ増やしていきます。自分でレシピを書きたいときは、ユーザーの `config.toml` の `[index] path` で、手元のインデックスを読ませることもできます。

## インストール済みのライブラリを使う

Vulkan SDK のように、ふつうはインストーラーで入れるものもあります。そうしたライブラリは、`system = true` でインストール済みのものを使えます。

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

cuno は `VULKAN_SDK` からインストール先を見つけて、ヘッダーとライブラリを使います。レシピに用意された機能があれば、`features` で選ぶこともできます。

## ライセンスも見える

ライブラリを使うなら、そのライセンスも知っておきたいところです。`cuno tree` は、依存ごとのライセンスを並べて表示します。

```sh
cuno tree
```

<video src="../../../assets/news/cuno-0-4-0/tree.webm" autoplay loop muted playsinline></video>

LGPL のライブラリを静的にリンクしようとしたとき、GPL のライブラリを使うとき、ライセンスが読めないときは、cuno が警告します。

## `cuno vendor`

`cuno vendor` は、依存のソースをリポジトリの中（`vendor/`）に置きます。そのあとのビルドは、ネットワークに頼らず `vendor/` のソースを使います。社内のネットワークの都合や、長く残すプロジェクトのために、依存をまるごと手元に置いておけます。

## カスタムルール

ゲームを作っていると、シェーダーのコンパイルのように、ソースから何かを作る手順がどうしても出てきます。`[[build.rule]]` で、その手順を `Cuno.toml` に書けるようになりました。

```toml
[[build.rule]]
inputs  = ["shaders/*.frag"]
command = ["glslc", "{in}", "-o", "{out}"]
outputs = ["shaders/{stem}.spv"]
```

<video src="../../../assets/news/cuno-0-4-0/rule.webm" autoplay loop muted playsinline></video>

ルールは、読んだファイルが変わったときだけ、もう一度動きます。ルールが C/C++ のソースを作れば、それもパッケージと一緒にコンパイルされます。依存のパッケージのルールは、知らないプログラムが勝手に動かないよう、利用者が `allow-build = true` で許したときだけ動きます。

## 言語の標準は `c-std` と `cxx-std` に

`Cuno.toml` の `lang` と `edition` をやめて、言語ごとに標準を書くようにしました。

```toml
[package]
name = "game"
version = "0.1.0"
cxx-std = "c++20"
```

C と C++ が混ざったパッケージでも、それぞれの標準をはっきり書けます。`cuno new --std` で標準を、`cuno new --compiler` でコンパイラを選んでパッケージを作れます。**`lang` と `edition` を書いた `Cuno.toml` は、`c-std` と `cxx-std` に書き換えてください。**

## そのほかの変更

- 依存のパッケージをコンパイルするときも、`Compiling` の行が出るようになりました。
- レシピのライブラリのヘッダーは、システムヘッダーとして扱います。ライブラリの中の警告で、自分のビルドが止まることはありません。
- `cuno run` と `cuno test` は、プログラムがクラッシュしたときに、その終了コードの意味を示します。
- `[lint.check-options]` で、clang-tidy のチェックに設定を渡せます。
- cuno のメッセージに入った、目に見えない文字や向きを変える文字はエスケープして表示します。認証情報を含む依存の URL は受け付けません。

## これから

次のバージョンでは、いよいよ Windows の外に出ます。

- **Linux と macOS への対応**：cuno 自体の配布も含めて、Linux と macOS でも同じ流れが動くようにします。
- **クロスコンパイル**：`--target` で、Windows から Android や WebAssembly 向けにビルドできるようにします。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.3.0...v0.4.0)から、すべてのコミットと、そこにつながる PR をたどれます。
