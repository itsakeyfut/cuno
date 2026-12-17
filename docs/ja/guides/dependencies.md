# 依存ライブラリとレシピ

このページでは、SDL3 や GLM のような既存のライブラリと、Git・URL・手元のパスにある cuno のパッケージを依存に足す方法と、足したあとの管理のしかたを案内します。どちらも `Cuno.toml` の `[dependencies]` に 1 行で書きます。

## 2 種類の依存

| 依存 | `Cuno.toml` の書き方 | ビルドするもの |
|---|---|---|
| レシピのある既存のライブラリ（SDL3、GLFW など） | `sdl3 = "3.4"`（名前とバージョンだけ） | cuno が、レシピに書かれた方法で CMake を呼ぶ |
| cuno のパッケージ（`Cuno.toml` を持つもの） | `mylib = { git = "...", tag = "v1.0" }` など | cuno 自身 |

どちらの場合も、CMake を書く必要も、入れる必要もありません（[依存ライブラリの仕様](../specs/dependencies.md#方針-両立型)）。

## レシピで既存のライブラリを使う

GLM を使うとき、CMake では、たとえば FetchContent でこう書きます。

```cmake
include(FetchContent)
FetchContent_Declare(glm
  GIT_REPOSITORY https://github.com/g-truc/glm.git
  GIT_TAG 1.0.3)
FetchContent_MakeAvailable(glm)
target_link_libraries(app PRIVATE glm::glm)
```

cuno では、`cuno add` に名前を渡します（[コマンドの仕様](../specs/commands.md#cuno-add)）。

```sh
cuno add glm
```

```text
    Fetching glm (https://github.com/g-truc/glm/archive/refs/tags/1.0.3.tar.gz)
      Adding glm v1.0.3 (index)
     Locking app v0.1.0
     Locking glm v1.0.3
```

インクルードパスとリンクの設定は cuno がします。`Fetching` の行は、そのソースを初めて取得するときだけ出ます。取得したものは cuno の管理ディレクトリにキャッシュされます（[依存ライブラリの仕様](../specs/dependencies.md#取得とキャッシュ)）。

`Cuno.toml` には名前とバージョンだけが書かれます。バージョンは、Cargo と同じく「そのバージョン以上で互換なバージョン」を意味します（[依存ライブラリの仕様](../specs/dependencies.md#バージョン)）。

```toml
[dependencies]
glm = "1.0.3"
```

- いまレシピがあるのは、box2d、Catch2、Dear ImGui、EnTT、GLFW、GLM、GoogleTest、nlohmann/json、SDL3、spdlog、stb、tinygltf、Vulkan です。レシピは cuno に同梱されていて、取得しません。新しいライブラリは cuno の更新で届きます（[依存ライブラリの仕様](../specs/dependencies.md#インデックスとレシピ)）。
- バージョンを決めて足すには、`cuno add sdl3@3.4` のように書きます。
- 機能を選べるレシピもあります。Dear ImGui は、使うバックエンドを features で選びます（`glfw`・`sdl3`・`vulkan`）。選んだバックエンドが使うライブラリも、自動で依存に加わります。`vulkan` は、インストール済みの Vulkan SDK を使います（[依存ライブラリの仕様](../specs/dependencies.md#features条件付き機能)）。

  ```toml
  [dependencies]
  imgui = { version = "1", features = ["glfw", "vulkan"] }
  ```
- レシピのビルドに使う CMake と Ninja は、cuno がバージョンを固定して、初めて要るときに取得します。手元に入っている CMake は使わないので、マシンごとに CMake のバージョンが違っても、ビルドは変わりません。ライブラリは、パッケージと同じコンパイラと同じ C ランタイム（Windows なら `/MD`・`/MT` など）でビルドされるので、ランタイムの食い違いを自分でそろえる必要はありません（[依存ライブラリの仕様](../specs/dependencies.md#ビルド)）。
- 一度ビルドしたレシピのライブラリは、cuno の管理ディレクトリに置かれ、別のプロジェクトでも、`cuno clean` の後でも使い回されます（同じ節）。

### インストール済みのものを使う（Vulkan SDK など）

レシピの依存は、既定ではソースからビルドします。インストール済みのものを使いたいときは `system = true` を書きます。場所は、レシピが決めた環境変数（Vulkan なら `VULKAN_SDK`）から見つけます（[依存ライブラリの仕様](../specs/dependencies.md#システムライブラリvulkan-sdk-等)）。

Vulkan のレシピは、SDK のヘッダとライブラリを使うだけで、ソースからはビルドしません。`system = true` を書き忘れるとエラーになり、書き方が示されます。

```toml
[dependencies]
vulkan = { version = "1.4", system = true }
```

## cuno のパッケージを使う

`Cuno.toml` と `[lib]` を持つ cuno のパッケージは、Git、URL、手元のパスのどこからでも使えます（[依存ライブラリの仕様](../specs/dependencies.md#dependencies-の書き方)）。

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

- キーの名前は、そのパッケージの `[package] name` と同じでなければなりません。`cuno add` は取得してから名前を決めて書くので、コマンドを使えば間違えません。
- 依存のパッケージは `[lib]` を持つ必要があります。ライブラリの作り方は [ライブラリを作る](libraries.md) にあります。
- `url` は `https://` か `file://` だけです。`https://user:token@...` のように資格情報を書くとエラーになります。取得元は表示され、`Cuno.lock` に残るためです（同じ節）。
- `version = "0.3"` を添えると、取得したパッケージのバージョンがその条件を満たすかを確かめます。

## `Cuno.lock`

`Cuno.lock` は、マシンや CI ごとに違うバージョンの依存を取ってくることを防ぎます。取得した依存のバージョンとコミット（URL なら内容のハッシュ）は、`Cuno.toml` の隣の `Cuno.lock` に記録されます。`Cuno.lock` を Git にコミットしておけば、チームの全員と CI が、同じものでビルドできます（[依存ライブラリの仕様](../specs/dependencies.md#cunolock)）。

- `Cuno.toml` の依存の書き方が変わらない限り、記録どおりのものを使います。tag やブランチが動いても追いません。新しいものにするには `cuno update` を実行します（[依存ライブラリの仕様](../specs/dependencies.md#いつ取得し何を使うか)）。
- `Cuno.lock` は cuno が書きます。手で書き換える必要はありません。

## 依存を見る・更新する・消す

依存の確認、更新、削除には、次のコマンドを使います。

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

`cuno tree` の各行の末尾は、依存のライセンスです。配布の前に、何を取り込んでいるかを確かめられます（[コマンドの仕様](../specs/commands.md#cuno-tree)）。

## CI とオフライン

CI では `--locked` を、ネットワークにつながらない場所での作業には `--offline` を付けます。

```sh
cuno build --locked   # Cuno.lock を書き換える必要があればエラー（CI 用）
cuno fetch            # 依存を取得するだけ。オフラインで作業する前に
cuno build --offline  # ネットワークを使わない。キャッシュになければエラー
```

`--locked` と `--offline` は、`build`・`run`・`check`・`test`・`lint` と `fetch`・`tree` で使えます（[コマンドの仕様](../specs/commands.md#ビルド系コマンドと-lintbuild--run--check--test--lintで使えるもの)）。依存のソースをリポジトリに置くには `cuno vendor` を使います。使い方は [vendor](vendoring.md) にあります。

## ライセンスの警告

cuno は、依存のライセンスが配布に条件を付ける場合、ビルドのたびに警告します。LGPL のライブラリを静的にリンクする場合と、GPL・AGPL のライブラリをリンクする場合に警告します。ビルドは止まりません。配布するときに、ライセンスが求めることを確かめてください（[依存ライブラリの仕様](../specs/dependencies.md#リンク方式)）。

## 予定

- 依存ごとのリンク方式（`link = "dynamic"`）と、`default-features`・`optional`・`package`: 予定（時期未定、[依存ライブラリの仕様](../specs/dependencies.md#リンク方式)、[設定ファイルの仕様](../specs/manifest.md#未実装の項目)）。いまは書くとエラーになります。
- レシピの追加（SDL_image などの SDL の拡張、fmt、zlib など）: 予定（マイルストーンごとに 5 つほど。[ロードマップ](../roadmap.md#レシピの候補)）。
- ビルドしたライブラリを複数のマシンで使い回すバイナリキャッシュと、公開のパッケージサービス: 予定（時期未定、[依存ライブラリの仕様](../specs/dependencies.md#バイナリキャッシュ)）。
