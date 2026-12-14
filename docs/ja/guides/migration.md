# ほかのツールからの移行

CMake、Visual Studio、ctest、clang-format などから cuno に移るとき、「前はこうしていたけど、cuno ではどうするの？」に答えるページです。ツールごとに表にまとめました。移行は複数のツールから一度に行うことが多いので、関係する節を続けて読めるよう 1 ページにしています。

## まず、並べてみる

よくある `CMakeLists.txt` です。C++20 で、ヘッダのディレクトリを足し、マクロを定義し、`d3d12` をリンクし、警告をエラーにします。

```cmake
cmake_minimum_required(VERSION 3.20)
project(mygame CXX)
set(CMAKE_CXX_STANDARD 20)
add_executable(mygame src/main.cpp src/renderer.cpp src/audio.cpp)
target_include_directories(mygame PRIVATE third_party/include)
target_compile_definitions(mygame PRIVATE NOMINMAX)
target_link_libraries(mygame PRIVATE d3d12)
if(MSVC)
  target_compile_options(mygame PRIVATE /W4 /WX)
else()
  target_compile_options(mygame PRIVATE -Wall -Wextra -Werror)
endif()
```

cuno では、同じことをこう書きます。

```toml
# Cuno.toml
[package]
name = "mygame"
version = "0.1.0"
cxx-std = "c++20"

[build]
include-dirs = ["third_party/include"]
defines = ["NOMINMAX"]
links = ["d3d12"]
warnings = "all"
warnings-as-errors = true
```

ソースの一覧はありません。`src/` 以下のソースはすべてコンパイルされます。コンパイラごとの `if` もありません。`warnings` と `warnings-as-errors` を、cuno が選んだコンパイラのフラグにします（[コンパイラごとのガイド](compilers.md)）。

ビルドも、生成とビルドの 2 段階から、コマンド 1 つになります。

```sh
# CMake
cmake -S . -B build
cmake --build build

# cuno
cuno build
```

## 読み方

各表の右の列は、次の 3 種類のどれかです。

| 種類 | 書いていること |
|---|---|
| 今できること | cuno のコマンド、オプション、`Cuno.toml` の項目をそのまま書いています。 |
| 未対応（Mn） | cuno がまだ持っていないもの。その間どうするかと、対応する予定のマイルストーン（[ロードマップ](../roadmap.md)）を書いています。時期を決めていないものは「時期は未定」と書いています。 |
| 対応なし | cuno に同じ概念がないもの。代わりに cuno で何をするかを書いています。 |

cuno の設定は `Cuno.toml` 1 つに書きます。項目の詳細は [設定ファイルの仕様](../specs/manifest.md)、コマンドの詳細は [コマンドの仕様](../specs/commands.md) を見てください。

## CMake から

| CMake で | cuno で |
|---|---|
| `CMakeLists.txt` を書く | `Cuno.toml` を書く。`cuno new <パス>` で、設定なしでビルドできるパッケージを作れる |
| 既存のディレクトリに `CMakeLists.txt` を足す | `cuno init`。今あるソースから `Cuno.toml` を作る（[コマンドの仕様](../specs/commands.md)） |
| `cmake -S . -B build` → `cmake --build build` | `cuno build`。生成の段階はない |
| `add_executable(app src/main.cpp)` | 何も書かない。`src/main.cpp`（または `.c`）が既定の実行ファイルになる。名前やパスを変えるなら `[[bin]]` |
| 実行ファイルを複数作る | `src/bin/` にソースを置く（ファイルごとに 1 つ）、または `[[bin]]` を複数書く |
| `add_library(...)` | `[lib]`。`kind` で `static` / `shared` / `header-only` を選ぶ（[設定ファイルの仕様](../specs/manifest.md)） |
| ソースを `file(GLOB ...)` や一覧で列挙する | 何も書かない。`src/` 以下のソースはすべてコンパイルされる（`src/main.*` と `src/bin/` は実行ファイルの入口になり、それ以外がパッケージ本体として各実行ファイルにリンクされる） |
| `target_include_directories` | `[build]` の `include-dirs` |
| `target_compile_definitions` | `[build]` の `defines` |
| `target_compile_options` | 警告の強さなどは `[build]` の項目（`warnings`、`warnings-as-errors` など）。生のフラグはコンパイラごとに `[build.msvc]` などの `flags` |
| `target_link_libraries(app d3d12)`（システムライブラリ） | `[build]` の `links`。検索パスは `lib-dirs` |
| `target_link_libraries` の `PUBLIC` / `PRIVATE` / `INTERFACE` | 対応なし。1 つのパッケージの設定はそのパッケージ全体に効く。利用側に見せるヘッダは `[lib]` の `public-headers`（既定は `include/`）に置く（[プロジェクト構成の仕様](../specs/project-layout.md)） |
| `set(CMAKE_CXX_STANDARD 20)` | `[package]` の `cxx-std`（`c++20` など。C は `c-std`） |
| `-DCMAKE_BUILD_TYPE=Release` | `cuno build --release`。設定は `[profile.release]` |
| `$<CONFIG:Debug>` などの generator expression | 対応なし。構成ごとの設定は `[profile.dev.build]` / `[profile.release.build]`、コンパイラごとは `[build.msvc]` など、OS ごとは `[platform.windows.build]` などの表に書く |
| `if(WIN32)` / `if(MSVC)` | `[platform.windows.build]`、`[build.msvc]` |
| `option()` とキャッシュ変数 | 対応なし。値は `Cuno.toml` に書く。マシンごとの設定は `.cuno/config.toml` |
| `CMakePresets.json` | 対応なし。`.cuno/config.toml` と、`--release`、`--compiler` などのオプション |
| `-G "Visual Studio 17 2022"` / `-T ClangCL` | `[toolchain]` の `compiler`、または `cuno build --compiler clang-cl` |
| `find_package(Foo)` | レシピのあるライブラリは `cuno add <名前>`（SDL3、GLFW など）。Vulkan SDK のようにインストール済みのものは `system = true`。どちらでもないものは `include-dirs`、`links`、`lib-dirs` で指定する（[依存ライブラリの仕様](../specs/dependencies.md)） |
| `FetchContent` / `ExternalProject` | `[dependencies]` の `git` / `url`（`cuno add --git <URL>`）。CMake でビルドするライブラリは、レシピが裏で CMake を呼ぶ（[依存ライブラリの仕様](../specs/dependencies.md)） |
| `add_custom_command` / `add_custom_target` | `[[build.rule]]`。ビルド中にファイルを作り、読むものが変わったときだけ動き直す（[ビルドの仕様](../specs/build.md)） |
| `ctest` / `add_test` | 「ctest とテストフレームワークから」を参照 |
| `install()` / `export()` | 未対応（M14、`cuno install`） |
| `CMAKE_EXPORT_COMPILE_COMMANDS=ON` | 何もしない。`compile_commands.json` はビルドのたびにプロジェクト直下に書かれる |
| `cmake --build build --verbose` | `cuno build -v`（実行したコンパイラのコマンドを表示する） |
| `rm -rf build` | `cuno clean` |

## Visual Studio のプロジェクト（`.sln` / `.vcxproj`）から

| Visual Studio で | cuno で |
|---|---|
| ソリューションをビルドする（Ctrl+Shift+B） | `cuno build`。開発者コマンドプロンプトは要らない。cuno が Visual Studio を見つけて環境を整える |
| Debug / Release の構成を切り替える | 既定が dev（Debug 相当）。`cuno build --release` |
| プラットフォームの切り替え（x64 など） | x64 だけ。ほかのターゲットへのクロスコンパイルは未対応（M14、`--target`） |
| プラットフォーム ツールセット（v143、ClangCL） | `[toolchain]` の `compiler`（`msvc` / `clang-cl` / `clang`）。最低バージョンは `[toolchain.version]` |
| プロパティページの「追加のインクルード ディレクトリ」 | `[build]` の `include-dirs` |
| 「プリプロセッサの定義」 | `[build]` の `defines`。構成ごとは `[profile.dev.build]` / `[profile.release.build]` |
| 「警告レベル」「警告をエラーとして扱う」 | `[build]` の `warnings`、`warnings-as-errors` |
| 「ランタイム ライブラリ」（/MD、/MT） | `[build]` の `runtime`（`dynamic` / `static`） |
| 「追加の依存ファイル」（`d3d12.lib`） | `[build]` の `links`（`.lib` は付けずに `d3d12`） |
| 「追加のオプション」（コンパイラ） | `[build.msvc]` の `flags` |
| 「サブシステム」（コンソール / Windows） | `[[bin]]` の `subsystem`（`console` / `windows`） |
| プロパティシート（`.props`）で設定を共有する | 対応なし。設定は `Cuno.toml` に書き、マシンごとの設定は `.cuno/config.toml` |
| F5 でデバッグ実行する | `cuno ide vs` で Visual Studio のソリューションを作り、F5 でデバッグする（ビルドは cuno が行う。[コマンドの仕様](../specs/commands.md#cuno-ide-vs)）。VS Code なら `cuno ide vscode`（[コマンドの仕様](../specs/commands.md#cuno-ide-vscode)） |
| 実行する（Ctrl+F5） | `cuno run`。作業ディレクトリはプロジェクトのルート |
| 「コマンド引数」 | `cuno run -- <引数>` |
| スタートアップ プロジェクトを選ぶ | `cuno run --bin <名前>` |
| ソリューションに複数のプロジェクトを並べる | ワークスペース（[ワークスペース](workspaces.md)） |
| テスト エクスプローラー | `cuno test`。「ctest とテストフレームワークから」を参照 |
| 環境が足りないときに調べる | `cuno doctor` |

## Ninja / Make から

| Ninja / Make で | cuno で |
|---|---|
| `ninja` / `make` | `cuno build`。cuno が自分でビルドするので、Ninja も Make も要らない |
| `make -j8` | `cuno build -j 8`（既定は CPU コア数） |
| 変更したファイルだけビルドし直す | 何もしない。変わったソースと、それが include するヘッダを cuno が追う |
| `make clean` | `cuno clean` |
| `make run` などの自前のターゲット | `cuno run`。ファイルを作る自前の処理は `[[build.rule]]`（[ビルドの仕様](../specs/build.md)） |
| `CFLAGS` / `CXXFLAGS` | `[build]` の項目。生のフラグは `[build.msvc]` などの `flags` |
| 依存ファイル（`-MMD`、`.d`）を自分で扱う | 何もしない |

## ctest とテストフレームワークから

cuno のテストは、同梱のヘッダで書き、`cuno test` で動かします。書き方は [テストの仕様](../specs/testing.md) にあります。C++20 では `cuno/test.hpp`、C と C++17 では `cuno/test.h` を使います。

| ctest / テストフレームワークで | cuno で |
|---|---|
| `enable_testing()` と `add_test(...)` | 何も書かない。`tests/` の直下のファイルと、`#ifdef CUNO_TEST` で囲んだソース内のテストが見つかる |
| `ctest` | `cuno test` |
| `ctest -R pattern` | `cuno test pattern`（名前に含む文字列で絞り込む） |
| `ctest -j8` | `cuno test -j 8`。テストは並列に動き（並列数の既定は CPU コア数）、1 つずつ別のプロセスで動く |
| `ctest --output-on-failure` | 何もしない。失敗したテストの出力は既定で表示される。常に表示するなら `cuno test --nocapture` |
| GoogleTest の `TEST(Suite, Name)` | `test("name", [] { ... })`（C++20）、`cuno_test("name")`（C / C++17） |
| `EXPECT_EQ(a, b)` / `ASSERT_EQ(a, b)` | `expect(eq(a, b))` / `require(eq(a, b))`、または `cuno_check_eq(a, b)` / `cuno_require_eq(a, b)` |
| Catch2 の `CHECK` / `REQUIRE`、doctest の `CHECK` / `REQUIRE` | `expect` / `require`、または `cuno_check` / `cuno_require` |
| 浮動小数点数の比較（`EXPECT_NEAR`、`Approx`） | `approx(a, b, 誤差)`、`cuno_check_approx(a, b, 誤差)` |
| `EXPECT_THROW` | `throws<例外型>(関数)` |
| `GTEST_SKIP()` | `skip(理由)`、`cuno_skip(理由)` |
| 既存の GoogleTest / Catch2 / doctest のテストをそのまま動かす | 未対応（M10、`[test]` の `framework`）。その間は cuno のテストに書き直すか、別の実行ファイルとして `src/bin/` に置いて `cuno run --bin` で動かす |
| ベンチマーク（Google Benchmark など） | 未対応（M10、`cuno bench`） |

## clang-format から

| clang-format で | cuno で |
|---|---|
| `.clang-format` を書く | `Cuno.toml` の `[fmt]` に書く。`style`（`cuno`、`llvm`、`google`、`microsoft` など）、`indent-width`、`column-limit`、`use-tabs` |
| `.clang-format` のほかのオプション | `[fmt.clang-format]` に clang-format のオプションをそのまま書く |
| `clang-format -i $(git ls-files '*.cpp' '*.h')` | `cuno fmt`。パッケージのコード（`src/`、`tests/`、`examples/`、`benches/` など）を対象にする |
| CI で `clang-format --dry-run --Werror` | `cuno fmt --check`（整形されていないファイルがあれば終了コード 1） |
| 整形しないファイルを除く | `[fmt]` の `exclude` |
| エディタが `.clang-format` を読む | 何もしない。`cuno build`、`cuno fmt`、`cuno lint` が `Cuno.toml` から `.clang-format` をプロジェクト直下に書き出す |

## clang-tidy から

| clang-tidy で | cuno で |
|---|---|
| `.clang-tidy` の `Checks:` を書く | `Cuno.toml` の `[lint]`。`preset`（`recommended` / `strict` / `none`）を選び、`allow` / `warn` / `deny` で調整する |
| `WarningsAsErrors:` | `[lint]` の `deny` |
| `run-clang-tidy -p build` | `cuno lint`。`compile_commands.json` は cuno が用意する |
| `clang-tidy --fix` | `cuno lint --fix` |
| 解析しないファイルを除く | `[lint]` の `exclude` |
| エディタが `.clang-tidy` を読む | 何もしない。`cuno build`、`cuno fmt`、`cuno lint` が `Cuno.toml` から `.clang-tidy` をプロジェクト直下に書き出す |

## vcpkg / Conan から

依存は Git・URL・パスから取得するか、cuno に同梱のレシピインデックスから名前で追加します。レシピは、cuno の形でない既存のライブラリを CMake でビルドします（[依存ライブラリの仕様](../specs/dependencies.md)）。

| vcpkg / Conan で | cuno で |
|---|---|
| `vcpkg.json` / `conanfile.txt` に依存を書く | `Cuno.toml` の `[dependencies]`（レシピの名前と版、または Git・URL・パス） |
| `vcpkg install sdl3` / `conan install` | `cuno add sdl3`（レシピインデックスから）、または `cuno add --git <URL>` / `cuno add --url <URL>` |
| `vcpkg-configuration.json` のベースライン、`conan.lock` | `Cuno.lock`（`cuno update` で更新） |
| features（vcpkg）/ options（Conan） | 依存の `features`（レシピが持つ機能を選ぶ）（[依存ライブラリの仕様](../specs/dependencies.md)） |
| バイナリキャッシュ | レシピでビルドした依存は cuno home に置かれ、マシン内のプロジェクト間で共有される。チームや CI での共有は未対応（時期は未定） |
| 依存のソースをリポジトリに置く | `cuno vendor`。依存のソースを `vendor/` に写し、取得せずにビルドできるようにする（[依存ライブラリの仕様](../specs/dependencies.md)） |
| ビルド済みのライブラリを使う | `[build]` の `include-dirs`、`lib-dirs`、`links` |

## Cargo から

cuno は Cargo を手本にしているので、多くのことは同じ形でできます。

| Cargo で | cuno で |
|---|---|
| `cargo new` | `cuno new` |
| `cargo init` | `cuno init` |
| `cargo build` / `cargo build --release` | `cuno build` / `cuno build --release` |
| `cargo run -- args` / `cargo run --bin name` | `cuno run -- args` / `cuno run --bin name` |
| `cargo check` | `cuno check`（`--tests`、`--all-targets` も同じ） |
| `cargo test filter` | `cuno test filter`。`#[cfg(test)]` の代わりに `#ifdef CUNO_TEST` |
| `cargo fmt` / `cargo fmt --check` | `cuno fmt` / `cuno fmt --check` |
| `cargo clippy` / `cargo clippy --fix` | `cuno lint` / `cuno lint --fix` |
| `cargo clean` | `cuno clean` |
| `Cargo.toml` の `[package]`、`[[bin]]`、`[profile.release]` | `Cuno.toml` の同じ名前の表 |
| `.cargo/config.toml` | `.cuno/config.toml` |
| `[dependencies]` | `[dependencies]`（`git`・`url`・`path`、または cuno に同梱のレシピインデックスの名前と版） |
| `cargo add` / `cargo remove` | `cuno add <名前>`（`--git`・`--url`・`--path`） / `cuno remove` |
| `cargo update` / `cargo tree` / `cargo fetch` | `cuno update` / `cuno tree` / `cuno fetch` |
| `build.rs` | ファイルを作る処理は `[[build.rule]]`（[ビルドの仕様](../specs/build.md)）。Lua のビルドスクリプトは未対応（時期は未定） |
| `rustup` | `cuno toolchain list`（見つけたコンパイラ）と `cuno toolchain default`（既定のコンパイラ）。コンパイラのインストールは未対応（M14） |
| `rustup update`（ツール自体の更新） | `cuno self update` |
| `cargo install --path .` | 未対応（M14、`cuno install`） |
| ワークスペース | `[workspace]`（[ワークスペース](workspaces.md)） |

## Premake から

| Premake で | cuno で |
|---|---|
| `premake5.lua` を書く | `Cuno.toml` を書く。Lua のスクリプトは要らない |
| `premake5 vs2022` でプロジェクトを生成してビルドする | `cuno build`。生成の段階はない。Visual Studio で開くソリューションは `cuno ide vs` で作る（[コマンドの仕様](../specs/commands.md#cuno-ide-vs)） |
| `kind "ConsoleApp"` / `"WindowedApp"` | `[[bin]]` の `subsystem`（`console` / `windows`） |
| `kind "StaticLib"` / `"SharedLib"` | `[lib]` の `kind`（`static` / `shared`）（[設定ファイルの仕様](../specs/manifest.md)） |
| `files { "src/**.cpp" }` | 何も書かない。`src/` 以下のソースはすべてコンパイルされる（`src/main.*` と `src/bin/` は実行ファイルの入口になり、それ以外がパッケージ本体として各実行ファイルにリンクされる） |
| `includedirs` / `defines` / `links` / `libdirs` | `[build]` の `include-dirs` / `defines` / `links` / `lib-dirs` |
| `buildoptions` | `[build.msvc]` などの `flags` |
| `configurations { "Debug", "Release" }` と `filter "configurations:Debug"` | `[profile.dev.build]` / `[profile.release.build]` |
| `filter "system:windows"` | `[platform.windows.build]` |
| `cppdialect "C++20"` | `[package]` の `cxx-std` |
| `staticruntime "On"` | `[build]` の `runtime = "static"` |
| `prebuildcommands` / 自前の Lua の処理 | ファイルを作る処理は `[[build.rule]]`（[ビルドの仕様](../specs/build.md)）。Lua のビルドスクリプトは未対応（時期は未定） |

## Meson から

| Meson で | cuno で |
|---|---|
| `meson.build` を書く | `Cuno.toml` を書く |
| `meson setup builddir` → `meson compile -C builddir` | `cuno build`。設定の段階はない |
| `executable('app', sources)` | 何も書かない。`src/main.cpp` が既定の実行ファイルになる |
| `meson test` | `cuno test` |
| `--buildtype=release` | `cuno build --release` |
| `default_options: ['cpp_std=c++20']` | `[package]` の `cxx-std` |
| `warning_level=3`、`werror=true` | `[build]` の `warnings`、`warnings-as-errors` |
| `meson_options.txt` | 対応なし。値は `Cuno.toml` に書き、マシンごとの設定は `.cuno/config.toml` |
| `dependency('zlib')`、wrap | `cuno add <名前>`（レシピインデックス）、または `[dependencies]` の `git` / `url`。インストール済みのものは `system = true`（[依存ライブラリの仕様](../specs/dependencies.md)） |
| `custom_target` | `[[build.rule]]`（[ビルドの仕様](../specs/build.md)） |
| クロスファイル（`--cross-file`） | 未対応（M14、`--target`） |

## Bazel から

| Bazel で | cuno で |
|---|---|
| `BUILD` と `MODULE.bazel` を書く | `Cuno.toml` を書く |
| `bazel build //app:main` | `cuno build` |
| `bazel run //app:main -- args` | `cuno run -- args` |
| `bazel test //...` | `cuno test` |
| `cc_binary` | `src/main.cpp` か `src/bin/`、または `[[bin]]` |
| `cc_library` | `[lib]`（[設定ファイルの仕様](../specs/manifest.md)） |
| `copts` / `defines` / `includes` | `[build.msvc]` などの `flags`、`[build]` の `defines`、`include-dirs` |
| `select({"@platforms//os:windows": ...})` | `[platform.windows.build]`。コンパイラごとは `[build.msvc]` など |
| `-c opt` | `cuno build --release` |
| `genrule` | `[[build.rule]]`（[ビルドの仕様](../specs/build.md)） |
| リモートキャッシュ / リモート実行 | 対応なし。ビルドキャッシュも使わない（時期は未定） |
| `bazel query`、`compile_commands.json` の抽出ツール | `compile_commands.json` はビルドのたびにプロジェクト直下に書かれる。パッケージの情報は `cuno metadata` が JSON で出す（[コマンドの仕様](../specs/commands.md#cuno-metadata)） |
