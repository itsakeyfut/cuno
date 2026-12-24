# cuno 0.1.0

*2026-11-26 · リリース*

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

### 設定なしで始められる

`cuno new` で、サンプルとテストと `.gitignore` が付いたパッケージができます。書かれる設定は、これだけです。

```toml
[package]
name = "mygame"
version = "0.1.0"
lang = "c++"
edition = "c++20"
```

Developer Command Prompt を開く必要もありません。cuno が Visual Studio（または Build Tools）と LLVM を見つけて、Windows のビルドに要る環境を自分で整えます。何が見つかって、何が足りないかは、`cuno doctor` に聞けば教えてくれます。

### 自前のビルドエンジン

`cuno build` と `cuno run` は、cuno に組み込んだビルドエンジンでビルドします。変わったファイルだけをビルドし直し、ヘッダーの依存も追いかけ、コンパイルは並列に進めます。プロファイルは `dev` と `release` の 2 つで、エディタのための `compile_commands.json` も書き出します。

```sh
cuno run              # dev でビルドして実行
cuno run --release    # release でビルドして実行
cuno check --tests    # テストも含めて、コンパイルが通るかだけ確かめる
```

コンパイラは MSVC、clang、clang-cl のどれでも使えます。どれかを特別扱いすることはありません。

### テストはコードのすぐ隣に

テストフレームワークを入れる必要はありません。cuno に同梱した `cuno/test.hpp`（C なら `cuno/test.h`）を使えば、テストをコードのすぐ隣に書けます。

```cpp
#include "calc.h"

int add(int a, int b) { return a + b; }

#ifdef CUNO_TEST
#include <cuno/test.hpp>

static cuno::test::suite tests = [] {
    using namespace cuno::test;

    test("add adds", [] {
        expect(eq(add(1, 2), 3));
        expect(eq(add(-1, 1), 0));
    });
};
#endif
```

`CUNO_TEST` は `cuno test` のときだけ定義されるので、テストが普段のビルドに紛れ込むことはありません。`tests/` に置いたテストも同じように書けます。`cuno test` は、テストを 1 つずつ別のプロセスで並列に動かし、出力もちゃんと取っておきます。

### 整形と静的解析も 1 つのファイルで

`cuno fmt` は clang-format を、`cuno lint` は clang-tidy を動かします。ルールは `cuno.toml` の `[fmt]` と `[lint]` に書くだけです。lint には `recommended`、`strict`、`none` の 3 つのプリセットがあり、チェックごとに `allow`、`warn`、`deny` を選べます。エディタが読む `.clang-format` と `.clang-tidy` は、cuno が `cuno.toml` から書き出すので、自分で書く必要はありません。

## これから

0.1.0 は、cuno の最初の一歩です。次のバージョンでは、こんなことに取り組みます。

- **GCC への対応**：MSVC と clang に続いて、GCC でも同じ流れ（`cuno new` から `cuno run` まで）が動くようにします。新しいコンパイラを足す手順も、ドキュメントにまとめます。
- **`cuno init`**：すでにあるディレクトリを、そのまま cuno のパッケージにできるようにします。
- **`cuno toolchain list` / `cuno toolchain default`**：マシンにあるコンパイラを一覧にして、ふだん使うものを選べるようにします。
- **`cuno self update`**：公開された最新のバージョンに、cuno 自身をコマンド 1 つで更新できるようにします。

その先では、`cuno add` でライブラリを足し、`cuno.lock` で同じバージョンを使い続けられるようにする予定です。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/commits/v0.1.0)から、すべてのコミットと、そこにつながる PR をたどれます。
