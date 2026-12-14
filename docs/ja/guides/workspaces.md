# ワークスペース

ライブラリと、それを使う複数のプログラム。そんな、いくつかのパッケージを 1 つのワークスペースにまとめれば、設定・依存・出力先を共有して、ルートからまとめてビルドできます。

## ワークスペースを作る

ゲームのエンジン（ライブラリ）と、それを使うゲームとエディタの 3 つのパッケージを例にします。リポジトリの例は [examples/cpp/workspace](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/workspace) です。

```text
my-game/
├── Cuno.toml          # [workspace] だけを書く
├── engine/            # ライブラリ
│   ├── Cuno.toml
│   ├── include/engine/engine.h
│   └── src/engine.cpp
├── game/              # engine を使うプログラム
│   ├── Cuno.toml
│   └── src/main.cpp
└── editor/            # engine を使うもう 1 つのプログラム
    ├── Cuno.toml
    └── src/main.cpp
```

CMake なら、ルートの `CMakeLists.txt` でサブディレクトリを並べ、それぞれの `CMakeLists.txt` でターゲットとリンクを書いていたところです。

```cmake
cmake_minimum_required(VERSION 3.20)
project(my_game CXX)
add_subdirectory(engine)
add_subdirectory(game)
add_subdirectory(editor)
```

cuno では、ルートの `Cuno.toml` に `[workspace]` を書き、`members` にメンバーのディレクトリを並べるだけです。ルートはパッケージを持てません（[設定ファイルの仕様](../specs/manifest.md#ルートとメンバー)）。

```toml
# my-game/Cuno.toml
[workspace]
members = ["engine", "game", "editor"]
```

メンバーは、それぞれ普通のパッケージです。ほかのメンバーには、今までどおり `path` で依存します。インクルードパスやリンクは書きません。

```toml
# my-game/game/Cuno.toml
[package]
name = "game"
version = "0.1.0"

[dependencies]
engine = { path = "../engine" }
```

- `members` にも `exclude` にもないパッケージがワークスペースの中にあれば、エラーになります。足し忘れたパッケージが、ワークスペースの設定を受け継がないままビルドされないようにするためです。ワークスペースと関係のないパッケージは `exclude` に書きます（[設定ファイルの仕様](../specs/manifest.md#探し方とコマンドの対象)）。

## コマンドの対象

どこで実行したかで、コマンドの対象が決まります。特定のメンバーだけを動かしたいときは `-p` で選びます（[設定ファイルの仕様](../specs/manifest.md#探し方とコマンドの対象)）。

| 実行した場所 | 対象 |
|---|---|
| ワークスペースのルート | 全メンバー |
| メンバーの中 | そのメンバー |

```sh
cuno build             # ルートで: 全メンバーをビルド
cuno build -p game     # game と、game が使う engine だけ
cuno run -p editor     # 実行ファイルを持つメンバーが 2 つ以上あれば -p で選ぶ
cd game && cuno run    # メンバーの中では、そのメンバー
```

- 一緒にビルドしたメンバーの最適化やデバッグ情報の設定が違うときは、`Finished` の行の角括弧（`[optimized]` など）を出しません（[コマンドの仕様](../specs/commands.md#cuno-build--cuno-check)）。
- レシピのビルドに使うツール（CMake・Ninja）の取得とライセンスの警告は、コマンドの対象のメンバーとその依存の分だけ行います。ビルドしないメンバーのためにネットワークへ出ることはありません（[設定ファイルの仕様](../specs/manifest.md#共有するもの)）。
- `-p <名前>`（`--package`）は繰り返せます。ビルド系のコマンドと `cuno lint`・`cuno fmt` で使えます。メンバーでない名前はエラーです。
- `cuno lint` と `cuno fmt` は、選んだメンバーをそれぞれの `[lint]`・`[fmt]` で解析・整形し、全体を 1 行にまとめて報告します。

## 共有するもの

メンバーは次のものを共有します。どれも、自分でそろえる必要はありません（[設定ファイルの仕様](../specs/manifest.md#共有するもの)）。

- **出力先**: ワークスペースのルートの `target/` 1 つ。メンバーの中で実行しても同じです。2 つのメンバーの実行ファイルが同じ名前ならエラーになります。
- **`Cuno.lock`**: ルートに 1 つ。全メンバーの依存を 1 つのグラフとして解決するので、同じライブラリは 1 つの版にそろいます。
- **`compile_commands.json`**: ルートに 1 つ。どのメンバーをビルドしても、全メンバーのソースを載せます。以前の版がメンバーの中に書いたものが残っていれば、エディタがそちらを先に読むので、消すよう警告します。
- **`.cuno/config.toml`**: ルートのものを読みます。
- **コンパイラ**: ワークスペースのメンバーは 1 つのコンパイラを使います。メンバーごとに選ばれるコンパイラが違えば、どのメンバーをビルドするときもエラーになります。

一緒にビルドする 2 つのメンバーが同じ依存を使うとき、その依存は 1 回だけビルドします。依存はそれを使うパッケージの `runtime`・`exceptions`・`rtti` でビルドされるので、この 2 つのメンバーでこれらの値が違えばエラーになります。全メンバーにそろえるには、次の `[workspace.build]` に書きます。

## 設定を受け継ぐ

警告をエラーにする設定を、全ターゲットにコンパイラごとに書いていませんか。

```cmake
if(MSVC)
  add_compile_options(/WX)
else()
  add_compile_options(-Werror)
endif()
```

cuno では、ルートの `[workspace.build]` に `warnings-as-errors = true` を 1 行書けば、全メンバーが受け継ぎます。コンパイラごとのフラグ（`/WX`・`-Werror`）には cuno が直します（[ビルドの仕様](../specs/build.md#設定とフラグの対応)）。

複数のリポジトリで共通の設定は、`[base]` で共有するファイルから受け継げます（[設定ファイルの仕様](../specs/manifest.md#共有する土台base)）。

ルートの `Cuno.toml` に書いた次の表は、全メンバーが受け継ぎます。メンバーの同じ表がその上に重なり、リストは足され、単一の値は上書きされます（[設定ファイルの仕様](../specs/manifest.md#受け継ぐ設定)）。

| ワークスペースの表 | メンバーの表 |
|---|---|
| `[workspace.build]` | `[build]` |
| `[workspace.build.<compiler>]` | `[build.<compiler>]` |
| `[workspace.toolchain]` | `[toolchain]` |
| `[workspace.fmt]` | `[fmt]` |
| `[workspace.lint]` | `[lint]` |

```toml
# my-game/Cuno.toml
[workspace]
members = ["engine", "game", "editor"]

[workspace.build]
warnings-as-errors = true

[workspace.toolchain]
compiler = "clang"

[workspace.lint]
deny = ["bugprone-*"]
```

- ワークスペースの表に書いたパス（`include-dirs`・`lib-dirs`）は、ワークスペースのルートから読みます。`[workspace.fmt]`・`[workspace.lint]` の `exclude` のパターンも、ルートからのパスに当てます（例: `engine/src/gen/**`、全メンバーなら `*/src/third_party/**`）。
- カスタムルールはワークスペースの表に書けません。メンバーの `[[build.rule]]` に書きます。

### 版と規格をそろえる

版や C/C++ の規格は、メンバーごとに違いうるので、受け継ぐキーをメンバーが書きます。`[workspace.package]` に書けるのは `version`・`c-std`・`cxx-std`・`license` です。

```toml
# my-game/Cuno.toml
[workspace.package]
version = "0.3.0"
cxx-std = "c++20"
```

```toml
# my-game/engine/Cuno.toml
[package]
name = "engine"
version.workspace = true
cxx-std.workspace = true
```

これで、版を上げるときはルートの 1 か所を変えるだけです。`.workspace = true` と書かなかったキーは、メンバー自身の値のままです。ワークスペースに値がないキーを受け継ごうとしたり、`name` のような受け継げないキーに書いたりすると、エラーになります。

## 依存をそろえる

ゲームとエディタの両方で SDL3 を使うとき、版の指定をメンバーごとに書きたくないときは？ メンバーが共通して使う依存を `[workspace.dependencies]` に書き、メンバーは名前で使います。`path` はワークスペースのルートから読みます（[設定ファイルの仕様](../specs/manifest.md#workspacedependencies)）。

```toml
# my-game/Cuno.toml
[workspace.dependencies]
engine = { path = "engine" }
sdl3 = "3.4"
```

```toml
# my-game/game/Cuno.toml
[dependencies]
engine = { workspace = true }
sdl3 = { workspace = true }
```

- メンバーが足せるのは `features`（ワークスペースの指定の後ろに足す）と `allow-build` だけです。`allow-build` は、メンバーが書けばその値を使います。それ以外のキーを足すか、ワークスペースにない名前を使うとエラーになります。
- 同じ依存を使う 2 つのメンバーは、ルートの `Cuno.lock` の 1 つの項目を共有します。
