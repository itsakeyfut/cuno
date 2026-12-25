# cuno 0.5.0

*2026-12-09 · リリース*

![cuno 0.5.0](../../../assets/news/thumbnail.svg)

いよいよ、cuno が Windows の外に出ます！ 0.5.0 から、**Linux** と **macOS** でも、Windows とまったく同じように cuno が動きます。

ビルド、実行、テスト、整形、静的解析。依存のライブラリも、レシピも。0.4.0 までに Windows でできるようになったことは、すべて Linux と macOS でもできます。Linux では GCC と Clang、macOS では Apple Clang と LLVM の Clang を使います。

## Linux で

Linux でも、することは変わりません。

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-5-0/run.webm" autoplay loop muted playsinline></video>

cuno は Linux の GCC と Clang を見つけて、ふだん使うものを選びます。見つけたものは、Windows と同じく `cuno toolchain list` で確かめられます。

```sh
cuno toolchain list
```

<video src="../../../assets/news/cuno-0-5-0/toolchain-list.webm" autoplay loop muted playsinline></video>

### 動く環境

| | |
|---|---|
| OS | Linux x86_64（glibc） |
| コンパイラ | GCC（自動で選ぶときの既定）と Clang |
| cuno 自身 | 静的にリンクした 1 つのバイナリ。どのディストリビューションでも、そのまま動きます |

- コンパイラは `PATH` から、C は `gcc` と `clang`、C++ は `g++` と `clang++` の名前で探します。`gcc-13` や `clang-18` のようなバージョン付きの名前は探さないので、使いたいときは `[toolchain.paths]` に書きます。
- ビルドするものは、コンパイラの既定（ホストの `x86_64-linux-gnu`）です。既定のターゲットが別のシステムを向いている GCC や Clang は、理由を添えて候補から外します。気づかないまま別のシステム向けにビルドしてしまわないためです。
- GCC が見つからないときは、ディストリビューションのパッケージマネージャーで入れるよう案内します。使える Clang があれば、そちらを使う道も示します。
- `msvc` と `clang-cl` は、Linux では選べません（選ぶとエラーにします）。名前を書くだけの `cuno new --compiler msvc` や `cuno toolchain default msvc` は受け付けます。

### Linux でのビルド

`Cuno.toml` はそのままで、Linux でも同じ意味でビルドします。Linux で変わるところは、次のとおりです。

| | Linux |
|---|---|
| 実行ファイル | 拡張子なし（`target/debug/hello`） |
| オブジェクト | `.o` |
| `static` のライブラリ | `lib<名前>.a`（GCC は `ar`、Clang は同じディレクトリの `llvm-ar`） |
| `shared` のライブラリ | `lib<名前>.so`。import ライブラリはありません |
| `shared` のパッケージのソース | `-fPIC -fvisibility=hidden` でコンパイルします |
| `static` のパッケージのソース | `-fPIC` でコンパイルします |
| `<NAME>_API` | `shared` では、公開する側も使う側も `__attribute__((visibility("default")))` |
| リンカ | ドライバの既定（システムの `ld`）。lld は使いません |
| `subsystem` | Linux では意味がないので、何もしません |

- `shared` のライブラリは `-Wl,-rpath,$ORIGIN`（RUNPATH）付きでリンクするので、実行ファイルの隣に置いた `.so` をそのまま見つけます。
- `runtime = "static"` は、GCC と Clang のどちらでも `-static-libgcc`（C++ では `-static-libstdc++` も）を付けて、GCC のランタイムと C++ の標準ライブラリを取り込みます。glibc は共有のままです。`dynamic` では何も付けません。
- Linux の Clang の `lto = true` は、`-flto -O<n>` でリンクします。
- `links = ["m"]` のようなシステムのライブラリは、`-lm` として渡します。

## macOS で

macOS（Apple シリコン、arm64）では、Xcode の **Apple Clang**（`apple-clang`）と、**LLVM の Clang**（`clang`）を使えます。自動で選ぶときの既定は `apple-clang` です。

- Apple Clang は、LLVM の Clang とは別のコンパイラとして扱います。バージョンの番号が Xcode に合わせた Apple のものだからです（Apple clang 16 は、おおよそ LLVM 17 にあたります）。`[toolchain.version]` に `clang = ">=17"` と書けば LLVM の番号、`apple-clang = ">=16"` と書けば Apple の番号として読みます。
- どちらも `PATH` の `clang` と `clang++` から探し、`--version` が `Apple clang version` で始まるものを `apple-clang` とします。別の場所のものは `[toolchain.paths] apple-clang` と `clang` に書きます。
- SDK は `xcrun --show-sdk-path` から見つけます。見つからないときは、`xcode-select --install` で Command Line Tools を入れるよう案内します。
- 動く最低の macOS のバージョンは指定しません。`MACOSX_DEPLOYMENT_TARGET` を設定すれば、それに従います。
- macOS では、Windows と同じく、ファイルの名前を大文字と小文字を区別せずに比べます。
- `msvc`、`clang-cl`、`gcc` は、macOS では選べません。

macOS で変わるところは、次のとおりです。

| | macOS |
|---|---|
| `static` のライブラリ | `lib<名前>.a`（Apple Clang は `ar`、LLVM の Clang は `llvm-ar`） |
| `shared` のライブラリ | `lib<名前>.dylib`（`@rpath` 付き） |
| `<NAME>_API` | Linux と同じ |
| リンカ | Apple の `ld` |
| `runtime = "static"` | **使えません。** C ランタイムも C++ の標準ライブラリも OS の共有ライブラリだからです。エラーにして、`[platform.macos.build]` で `"dynamic"` にするよう案内します |

ほかの OS では `"static"` のまま、macOS でだけ変えたいときは、こう書きます。

```toml
[build]
runtime = "static"

[platform.macos.build]
runtime = "dynamic"
```

## インストールは 1 行で

Linux と macOS では、シェルの 1 行で cuno を入れられます。

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

Windows と同じく、ダウンロードしたものはリリースの SHA-256 で確かめてから置きます。

- **置く場所**：cuno は `~/.cuno/bin` に入ります（Windows では `%USERPROFILE%\.cuno\bin`）。
- **`PATH`**：`~/.cuno/env` という小さなスクリプトを作り、`~/.profile`、`~/.bashrc`、`~/.zshenv` のうち、あるものにそれを読む 1 行（`. "$HOME/.cuno/env"`）を足します。新しいターミナルを開けば、`cuno` が使えます。それ以外のシェルを使っているときは、そのシェルの起動のファイルに同じ 1 行を足します。
- **別の場所に入れたいとき**：インストールの前に `CUNO_HOME` を設定しておけば、そこに入ります。絶対パスで書き、入れたあとも設定したままにします。
- **更新と取り除き方**：更新は `cuno self update`、取り除くのは `cuno self uninstall` だけです。Cargo で入れた cuno は、`cargo install --locked cuno` でもう一度ビルドして更新します。

macOS は、Apple シリコン（arm64）だけに対応しています。README に Windows、Linux、macOS のインストールのコマンドを並べ、新しい `INSTALL.md` に、それぞれのインストーラーの詳しい動きをまとめました。

## レシピインデックスに 5 つのライブラリ

レシピインデックスに、ゲームづくりでよく使う 5 つのライブラリが加わりました。

| ライブラリ | 中身 | 種類 |
|---|---|---|
| **GLFW** | ウィンドウと入力 | CMake でビルド |
| **Box2D** | 2D の物理エンジン | CMake でビルド |
| **glm** | グラフィックスのための数学 | ヘッダーだけ |
| **stb** | 画像の読み込みなど、1 ファイルで使えるライブラリ集 | ヘッダーだけ |
| **EnTT** | エンティティ・コンポーネント・システム | ヘッダーだけ |

たとえば Box2D なら、こうです。

```sh
cuno add box2d
```

<video src="../../../assets/news/cuno-0-5-0/add-box2d.webm" autoplay loop muted playsinline></video>

```cpp
#include <box2d/box2d.h>
#include <cstdio>

int main() {
    b2WorldDef def = b2DefaultWorldDef();
    def.gravity = {0.0f, -10.0f};
    b2WorldId world = b2CreateWorld(&def);

    b2BodyDef bodyDef = b2DefaultBodyDef();
    bodyDef.type = b2_dynamicBody;
    bodyDef.position = {0.0f, 10.0f};
    b2BodyId body = b2CreateBody(world, &bodyDef);
    b2Polygon box = b2MakeBox(0.5f, 0.5f);
    b2ShapeDef shapeDef = b2DefaultShapeDef();
    b2CreatePolygonShape(body, &shapeDef, &box);

    for (int i = 0; i < 60; ++i) b2World_Step(world, 1.0f / 60.0f, 4);
    std::printf("After one second the box is at y = %.2f\n", b2Body_GetPosition(body).y);
    b2DestroyWorld(world);
}
```

```sh
cuno run
```

<video src="../../../assets/news/cuno-0-5-0/run-box2d.webm" autoplay loop muted playsinline></video>

箱を高さ 10 から落として、1 秒後の位置を表示しています。上の録画は Linux で撮ったものですが、Windows でも macOS でも、同じコードがそのまま動きます。

### ヘッダーだけのライブラリ

glm、stb、EnTT のようなヘッダーだけのライブラリも、レシピで扱えるようになりました。何もビルドせず、展開したヘッダーのディレクトリを、システムヘッダーとしてインクルードパスに加えます。OS ごとに要るシステムのライブラリ（stb が Linux で使う `m` など）は、レシピが `[platform.<OS>]` に書いておきます。

### 上流のタグからバージョンを探す

レシピは、上流の Git のタグからリリースを探せるようになりました。新しいリリースが出れば、cuno の更新を待たずに使えます。

- `cuno add <名前>` は、cuno が確かめたメジャーバージョンの中で、いちばん新しいリリースを選びます。プレリリースは選びません。
- `cuno add <名前>@<条件>` で、バージョンを自分で選べます（`cuno add glfw@3.4`）。選んだバージョンが上流にあるかを、その場で確かめます。
- 上流から取ってきた配布物は、初めて取ってきたときの SHA-256 を `Cuno.lock` に記録し、次からはそれと照らし合わせます。cuno が確かめたバージョンは、初めて取ってくるときから、cuno が知る SHA-256 と照らし合わせます。
- タグを付けないライブラリ（stb など）は、これまでどおりレシピにバージョンを並べます。

### 進み具合の 1 行

レシピのソースを取ってきたり、ビルドしたりしているあいだは、いま動いているものを最後の行に 1 行で示し、書き換えながら更新します。SDL3 の初めてのビルドは 2 分ほどかかるので、止まって見えないようにするためです。端末に出していないときや `-q` のときは出しません。

## そのほかの変更

- `links` にライブラリのファイル名（`ssl.lib` や `libssl.so`）を書くと、どのコンパイラでも、代わりに書く名前（`ssl`）を添えてエラーにします。
- `[dependencies]` のまだ使えないキー（`link`、`default-features`）は、名前を挙げて断ります。
- `cuno new`、`cuno init`、`cuno vendor` は、git のフックが設定する変数（`GIT_DIR` など）を外して git を動かします。パッケージは、ちゃんと自分のリポジトリを持ちます。
- ほかの cuno が cuno home を使っているときは、待っていることを表示し、長く待ちすぎたときはエラーで知らせます。
- インストール済みのライブラリの環境変数が、Windows の今のドライブに依存するパス（`\x` や `C:x`）を指していれば断ります。
- MinGW のレシピの import ライブラリを、`ld` が見つけるのと同じ方法で見つけます。
- テストのヘッダーは、GCC と Clang の厳しい警告の設定でも、警告なしでビルドできます。`std::println` のない環境でも、C++23 のサンプルがビルドできます。
- `cuno add` や `cuno remove` は、`Cuno.toml` が読み取り専用なら、どの OS でも何も書かずにエラーにします。書き換えるときは、元のファイルの権限を引き継ぎます。

## これから

次のバージョンでは、毎日の開発をもっと快適にします。

- **IDE との連携**：`cuno ide vs` と `cuno ide vscode` で、Visual Studio や VS Code でそのまま開いて、デバッグできるようにします。`cuno metadata` で、ほかのツールにプロジェクトの情報を渡せるようにします。
- **ビルドの高速化**：ビルドキャッシュ、プリコンパイルヘッダ、ユニティビルドで、ビルドを速くします。
- **プロファイルの継承と `[alias]`**：独自のプロファイルを `inherits` で作り、よく使うコマンドに別名を付けられるようにします。
- **ワークスペース**：engine、game、editor のような複数のパッケージを、まとめてビルドできるようにします。

目標は、Visual Studio のデバッガで cuno のプロジェクトをデバッグでき、ワークスペースで複数のパッケージをまとめてビルドできることです。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.4.0...v0.5.0)から、すべてのコミットと、そこにつながる PR をたどれます。
