# ライブラリを作る

このページでは、ライブラリのパッケージを作り、静的ライブラリ・共有ライブラリ・ヘッダだけのライブラリから種類を選び、ほかのパッケージから使う方法を案内します。種類は `Cuno.toml` の 1 行で切り替えます。

## ライブラリのパッケージを作る

```sh
cuno new geom --lib
```

```text
geom/
├── Cuno.toml
├── include/geom/geom.h   # 公開ヘッダ
├── src/geom.cpp          # 実装と、ソース内テスト
└── tests/geom.cpp        # 公開ヘッダだけを使う結合テスト
```

`Cuno.toml` に `[lib]` があれば、そのパッケージはライブラリを 1 つ作ります。名前はパッケージ名で、中身は `src/` のソースです（[コマンドの仕様](../specs/commands.md#--lib-で生成するもの)、[プロジェクト構成の仕様](../specs/project-layout.md#ライブラリ)）。

```toml
[package]
name = "geom"
version = "0.1.0"
cxx-std = "c++20"

[lib]
kind = "static"
```

ビルドとテストには、実行ファイルのパッケージと同じコマンドを使います。

```sh
cuno build   # ライブラリを作る
cuno test    # ソース内テストと tests/ のテストを動かす
```

- `cuno build` は、ライブラリを `target/debug/lib/` に作ります（`geom.lib` や `libgeom.a`）。共有ライブラリの本体（Windows の DLL、Linux の `.so`）だけは、実行ファイルと同じ `target/debug/` に置きます。実行ファイルが、自分と同じディレクトリから見つけられるようにするためです（[プロジェクト構成の仕様](../specs/project-layout.md#ライブラリ)、[ビルドの仕様](../specs/build.md#出力先ディレクトリ)）。
- 実行ファイルのないライブラリのパッケージでは、`cuno run` はエラーになります。`src/main.cpp`（C なら `src/main.c`）を置けば、同じパッケージに実行ファイルも作れます。
- 既存のディレクトリをライブラリにするには `cuno init --lib` を使います（[コマンドの仕様](../specs/commands.md#cuno-init-パス)）。

## 公開ヘッダと `GEOM_API`

依存する側から見えるのは、公開ヘッダのディレクトリ（既定は `include/`）だけです。`src/` は見えません。公開ヘッダは `#include <geom/geom.h>` のように、パッケージ名のディレクトリを付けて読むのが `cuno new --lib` の形です（[プロジェクト構成の仕様](../specs/project-layout.md#ライブラリ)）。

Windows と Linux の両方で共有ライブラリを作るときは、ふつう次のようなマクロを書きます。

```cpp
#if defined(_WIN32)
#  if defined(GEOM_BUILDING)
#    define GEOM_API __declspec(dllexport)
#  else
#    define GEOM_API __declspec(dllimport)
#  endif
#else
#  define GEOM_API __attribute__((visibility("default")))
#endif
```

CMake の側にも、そのマクロのための定義と、公開しないものを隠す設定が要ります。

```cmake
add_library(geom SHARED src/geom.cpp)
target_include_directories(geom PUBLIC include)
target_compile_definitions(geom PRIVATE GEOM_BUILDING)
set_target_properties(geom PROPERTIES CXX_VISIBILITY_PRESET hidden)
```

cuno では、公開する宣言に `GEOM_API` を付けます。マクロの定義はどこにも書きません。

```cpp
#pragma once

namespace geom {

GEOM_API int add(int a, int b);

} // namespace geom
```

公開する関数や変数には、`<パッケージ名の大文字>_API`（`my-lib` なら `MY_LIB_API`）を付けます。このマクロは cuno が定義するので、自分では定義しません（[プロジェクト構成の仕様](../specs/project-layout.md#ライブラリ)）。

- 共有ライブラリでは、Windows の `__declspec(dllexport)` / `__declspec(dllimport)` や、Linux と macOS の `visibility("default")` になります。コンパイラと OS ごとの書き方を覚える必要はありません。
- 静的ライブラリとヘッダだけのライブラリでは空になります。あとで共有ライブラリに変えても、ヘッダは書き直さずに済みます。
- Linux でも、`_API` を付けたものだけが公開されます。付け忘れは、Windows で初めてリンクエラーになるのではなく、どの OS でも同じように分かります。

公開ヘッダのディレクトリは `[lib] public-headers` で変えられます。Unreal Engine 流に `Public/` に置くなら、次のように書きます。

```toml
[lib]
public-headers = ["Public"]
```

## 種類を選ぶ

ライブラリの種類は `[lib] kind` で選びます。共有ライブラリにするには `shared` にします。

| `kind` | 作るもの | 使われ方 |
|---|---|---|
| `static`（既定） | `.lib` / `.a` | 依存する側の実行ファイルに取り込まれる |
| `shared` | Windows では `.dll` とリンク用の `.lib`、Linux では `.so`、macOS では `.dylib` | 実行時に読み込まれる |
| `header-only` | なし | 公開ヘッダだけ |

（[設定ファイルの仕様](../specs/manifest.md#lib)、[ビルドの仕様](../specs/build.md#ライブラリの作成)）

- Linux では、`static` と `shared` のソースを cuno が `-fPIC` でコンパイルします。静的ライブラリをあとで共有ライブラリに取り込んでも、リンクで失敗しません（[ビルドの仕様](../specs/build.md#コンパイル)）。
- `static` と `shared` で `src/` にソースが 1 つもないとエラーになり、`header-only` にするよう案内します。ソースのないライブラリは、コンパイラによって作られなかったり空になったりして、依存する側で初めて壊れるためです。
- 逆に `header-only` で `src/` にソースがあるとエラーになります。依存する側にはソースが届かないためです。
- `shared` で `_API` を付けたものが 1 つもないと、MSVC はリンク用の `.lib` を作りません。cuno は、そのリンクを失敗にして理由を示します（[プロジェクト構成の仕様](../specs/project-layout.md#ライブラリ)）。

## ほかのパッケージから使う

依存する側の `Cuno.toml` に、ライブラリのパッケージを依存として書きます。手元にあるなら `cuno add --path`、Git にあるなら `cuno add --git` です（書き方は [依存ライブラリとレシピ](dependencies.md)）。

```sh
cd app
cuno add --path ../geom
```

```cpp
#include <iostream>

#include <geom/geom.h>

int main() {
    std::cout << "2 + 3 = " << geom::add(2, 3) << '\n';
    return 0;
}
```

```text
   Compiling geom v0.1.0 (path ../geom)
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.39s
     Running `target\debug\app.exe`
2 + 3 = 5
```

依存する側では、インクルードパスもリンクも書きません。

- cuno は、依存のライブラリを同じコンパイラと同じ設定でビルドし、公開ヘッダのディレクトリをインクルードパスに足して、ライブラリをリンクします（[依存ライブラリの仕様](../specs/dependencies.md#依存とともにビルドする)）。
- 依存がどの種類でリンクされるかは、そのパッケージの `[lib] kind` で決まります。共有ライブラリなら、DLL は依存する側の実行ファイルの隣に置かれるので、`cuno run` でもそのまま起動します。DLL を手でコピーする必要はありません。
- LGPL のライブラリを静的にリンクするときなど、ライセンスが配布に条件を付ける場合は、ビルドが警告します（[依存ライブラリの仕様](../specs/dependencies.md#リンク方式)）。

## 予定

- `[lib] sources` でソースのディレクトリを変える: 予定（時期未定、[設定ファイルの仕様](../specs/manifest.md#未実装の項目)）。いまは書くとエラーになります。
- 依存する側から、静的と共有を選び直す（依存の `link`）: 予定（時期未定、[依存ライブラリの仕様](../specs/dependencies.md#リンク方式)）。
