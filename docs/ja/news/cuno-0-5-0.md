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

Linux 版の cuno は、静的にリンクした 1 つのバイナリです。どのディストリビューションでも、そのまま動きます。

## macOS で

macOS（Apple Silicon）では、Xcode の Apple Clang と、LLVM の Clang を使えます。依存のライブラリも、レシピも、インストール済みのライブラリも、Linux や Windows と同じように使えます。

## インストールは 1 行で

Linux と macOS では、シェルの 1 行で cuno を入れられます。

```sh
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

Windows と同じく、ダウンロードしたものはリリースの SHA-256 で確かめてから置きます。

- **置く場所**：cuno は `~/.cuno/bin` に入ります（Windows では `%USERPROFILE%\.cuno\bin`）。
- **`PATH`**：`~/.cuno/env` という小さなスクリプトを作り、`~/.profile`、`~/.bashrc`、`~/.zshenv` のうち、あるものにそれを読む 1 行を足します。新しいターミナルを開けば、`cuno` が使えます。
- **別の場所に入れたいとき**：インストールの前に `CUNO_HOME` を設定しておけば、そこに入ります。
- **更新と取り除き方**：更新は `cuno self update`、取り除くのは `cuno self uninstall` だけです。

macOS は、Apple Silicon（arm64）だけに対応しています。

## レシピインデックスに 5 つのライブラリ

レシピインデックスに、ゲームづくりでよく使う 5 つのライブラリが加わりました。

- **GLFW**：ウィンドウと入力
- **Box2D**：2D の物理エンジン
- **glm**：グラフィックスのための数学
- **stb**：画像の読み込みなど、1 ファイルで使えるライブラリ集
- **EnTT**：エンティティ・コンポーネント・システム

glm、stb、EnTT のようなヘッダーだけのライブラリも、レシピで扱えるようになりました。たとえば Box2D なら、こうです。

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

レシピは、上流のタグからリリースを探すようになりました。`cuno add <名前>` は、cuno が確かめたメジャーバージョンの中で、いちばん新しいリリースを選びます。バージョンを自分で選んだときは、そのバージョンが上流にあるかを、その場で確かめます。レシピのソースの取得とビルドの進み具合は、1 行で表示します。

## そのほかの変更

- `links` にライブラリのファイル名（`ssl.lib` や `libssl.so`）を書くと、どのコンパイラでも、代わりに書く名前を添えてエラーにします。
- `cuno new`、`cuno init`、`cuno vendor` は、git のフックが設定する変数（`GIT_DIR` など）を外して git を動かします。パッケージは、ちゃんと自分のリポジトリを持ちます。
- ほかの cuno が cuno home を使っているときは、待っていることを表示し、長く待ちすぎたときはエラーで知らせます。
- テストのヘッダーは、GCC と Clang の厳しい警告の設定でも、警告なしでビルドできます。

## これから

次のバージョンでは、毎日の開発をもっと快適にします。

- **IDE との連携**：`cuno ide vs` と `cuno ide vscode` で、Visual Studio や VS Code でそのまま開いて、デバッグできるようにします。`cuno metadata` で、ほかのツールにプロジェクトの情報を渡せるようにします。
- **ビルドの高速化**：ビルドキャッシュ、プリコンパイルヘッダ、ユニティビルドで、ビルドを速くします。
- **プロファイルの継承と `[alias]`**：独自のプロファイルを `inherits` で作り、よく使うコマンドに別名を付けられるようにします。
- **ワークスペース**：engine、game、editor のような複数のパッケージを、まとめてビルドできるようにします。

目標は、Visual Studio のデバッガで cuno のプロジェクトをデバッグでき、ワークスペースで複数のパッケージをまとめてビルドできることです。

ぜひ cuno を触ってみてください。うまく動かないところや、こうなってほしいところがあれば、[Issue](https://github.com/itsakeyfut/cuno/issues) で教えてもらえるとうれしいです。

変更をすべて見たい方は、[コミットの履歴](https://github.com/itsakeyfut/cuno/compare/v0.4.0...v0.5.0)から、すべてのコミットと、そこにつながる PR をたどれます。
