# 依存ライブラリとレシピ

このページを読むと、SDL3 などの既存のライブラリや、Git・URL・手元にある cuno のパッケージを依存として足し、ビルドに使えるようになります。

## 2 種類の依存

| 依存 | `Cuno.toml` の書き方 | ビルドするもの |
|---|---|---|
| レシピのある既存のライブラリ（SDL3、GLFW など） | `sdl3 = "3.4"`（名前と版だけ） | cuno が、レシピに書かれた方法で CMake を呼ぶ |
| cuno のパッケージ（`Cuno.toml` を持つもの） | `mylib = { git = "...", tag = "v1.0" }` など | cuno 自身 |

どちらも、利用者が CMake を書いたり入れたりする必要はありません（[dependencies.md](../specs/dependencies.md#方針-両立型)）。

## レシピで既存のライブラリを使う

名前を渡すだけで足せます（[commands.md](../specs/commands.md#cuno-add)）。

```sh
cuno add glm
```

```text
    Fetching glm (https://github.com/g-truc/glm/archive/refs/tags/1.0.3.tar.gz)
      Adding glm v1.0.3 (index)
     Locking app v0.1.0
     Locking glm v1.0.3
```

`Fetching` の行は、そのソースを初めて取得するときだけ出ます。取得したものは cuno の管理ディレクトリにキャッシュされます（[dependencies.md](../specs/dependencies.md#取得とキャッシュ)）。

`Cuno.toml` には名前と版だけが書かれます。版は、Cargo と同じく「その版以上で互換な版」を意味します（[dependencies.md](../specs/dependencies.md#バージョン)）。

```toml
[dependencies]
glm = "1.0.3"
```

- いまレシピがあるのは、box2d、Dear ImGui、EnTT、GLFW、GLM、nlohmann/json、SDL3、spdlog、stb、tinygltf、Vulkan です。レシピは cuno に同梱されていて、取得しません。新しいライブラリは cuno の更新で届きます（[dependencies.md](../specs/dependencies.md#インデックスとレシピ)）。
- 版を決めて足すなら `cuno add sdl3@3.4` です。
- 機能を選べるレシピもあります。Dear ImGui は、使うバックエンドを features で選びます（`glfw`・`sdl3`・`vulkan`）。選んだバックエンドが使うライブラリも、依存に加わります。`vulkan` は、インストール済みの Vulkan SDK を使います（[dependencies.md](../specs/dependencies.md#features条件付き機能)）。

  ```toml
  [dependencies]
  imgui = { version = "1", features = ["glfw", "vulkan"] }
  ```
- レシピのビルドに使う CMake と Ninja は、cuno が版を固定して、初めて要るときに取得します。手元に入っている CMake は使いません。ライブラリは、パッケージと同じコンパイラと同じ C ランタイムでビルドされます（[dependencies.md](../specs/dependencies.md#ビルド)）。

### インストール済みのものを使う（Vulkan SDK など）

レシピの依存は、既定ではソースからビルドします。インストール済みのものを使うなら `system = true` を書きます。場所は、レシピが決めた環境変数（Vulkan なら `VULKAN_SDK`）から見つけます（[dependencies.md](../specs/dependencies.md#システムライブラリvulkan-sdk-等)）。

Vulkan のレシピは、SDK のヘッダとライブラリを使うだけで、ソースからはビルドしません。`system = true` を書かないとエラーになり、書き方を示します。

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

## cuno のパッケージを使う

`Cuno.toml` と `[lib]` を持つ cuno のパッケージは、Git、URL、手元のパスから使えます（[dependencies.md](../specs/dependencies.md#dependencies-の書き方)）。

```sh
cuno add --git https://github.com/example/geom.git --tag v0.3.0
cuno add --url https://example.com/mylib-1.0.zip
cuno add --path ../local
```

```toml
[dependencies]
geom = { git = "https://github.com/example/geom.git", tag = "v0.3.0" }   # tag / rev / branch のどれか
mylib = { url = "https://example.com/mylib-1.0.zip" }                     # .zip / .tar.gz
local = { path = "../local" }
```

- キーの名前は、そのパッケージの `[package] name` と同じでなければなりません。`cuno add` は取得してから名前を決めて書きます。
- 依存のパッケージは `[lib]` を持つ必要があります。ライブラリの作り方は [ライブラリを作る](libraries.md) にあります。
- `url` は `https://` か `file://` だけです。`https://user:token@...` のように資格情報を書くとエラーになります。取得元は表示され、`Cuno.lock` に残るためです（同じ節）。
- `version = "0.3"` を添えると、取得したパッケージの版がその条件を満たすかを確かめます。

## `Cuno.lock`

取得した依存の版とコミット（URL なら内容のハッシュ）は、`Cuno.toml` の隣の `Cuno.lock` に記録されます。`Cuno.lock` は Git にコミットします。チームの全員と CI が、同じものでビルドできます（[dependencies.md](../specs/dependencies.md#cunolock)）。

- `Cuno.toml` の依存の書き方が変わらない限り、記録どおりのものを使います。tag やブランチが動いても追いません。新しいものにするのは `cuno update` です（[dependencies.md](../specs/dependencies.md#いつ取得し何を使うか)）。
- `Cuno.lock` は cuno が書きます。手で書き換えません。

## 依存を見る・更新する・消す

```sh
cuno tree           # 依存のつながりと、ライセンス
cuno update         # すべての依存を取り直して Cuno.lock を書き換える
cuno update glm     # glm と、その先の依存だけ
cuno remove glm     # Cuno.toml と Cuno.lock から消す
```

```text
app v0.1.0
└── glm v1.0.3 (index) MIT
```

`cuno tree` の各行の末尾は、依存のライセンスです（[commands.md](../specs/commands.md#cuno-tree)）。

## CI とオフライン

```sh
cuno build --locked   # Cuno.lock を書き換える必要があればエラー（CI 用）
cuno fetch            # 依存を取得するだけ。オフラインで作業する前に
cuno build --offline  # ネットワークを使わない。キャッシュになければエラー
```

`--locked` と `--offline` は、`build`・`run`・`check`・`test`・`lint` と `fetch`・`tree` で使えます（[commands.md](../specs/commands.md#ビルド系コマンドと-lintbuild--run--check--test--lintで使えるもの)）。依存のソースをリポジトリに置くなら `cuno vendor` を使います。使い方は [vendor](vendoring.md) にあります。

## ライセンスの警告

ビルドのとき、LGPL のライブラリを静的にリンクする場合と、GPL・AGPL のライブラリをリンクする場合に警告します。ビルドは止まりません。配布するときに、ライセンスが求めることを確かめてください（[dependencies.md](../specs/dependencies.md#リンク方式)）。

## 予定

- 依存ごとのリンク方式（`link = "dynamic"`）と、`default-features`・`optional`・`package`: 予定（時期未定、[dependencies.md](../specs/dependencies.md#リンク方式)、[manifest.md](../specs/manifest.md#mvp-で実装する範囲)）。いまは書くとエラーになります。
- レシピの追加（SDL_image などの SDL の拡張、fmt、zlib など）: 予定（マイルストーンごとに 5 つほど。[roadmap.md](../roadmap.md#レシピの候補)）。
- ビルドしたライブラリを複数のマシンで使い回すバイナリキャッシュと、公開のパッケージサービス: 予定（時期未定、[dependencies.md](../specs/dependencies.md#バイナリキャッシュ)）。
