# カスタムビルドルール

このページでは、シェーダーのコンパイルやコードの生成のように、C/C++ のコンパイルではない手順を `Cuno.toml` に書いて、ビルドの一部にする方法を案内します。

## ルールを書く

シェーダーをビルドの一部にするには、CMake では、たとえば次のようにファイルを集め、1 つずつ `add_custom_command` を作り、ターゲットにつなぎます。

```cmake
file(GLOB SHADERS ${CMAKE_SOURCE_DIR}/shaders/*.glsl)
foreach(src ${SHADERS})
  get_filename_component(name ${src} NAME_WLE)
  set(spv ${CMAKE_BINARY_DIR}/${name}.spv)
  add_custom_command(
    OUTPUT ${spv}
    COMMAND glslc -fshader-stage=frag ${src} -o ${spv}
    DEPENDS ${src})
  list(APPEND SPVS ${spv})
endforeach()
add_custom_target(shaders ALL DEPENDS ${SPVS})
add_dependencies(game shaders)
```

cuno では、`[[build.rule]]` に「このファイルの 1 つずつを、このコマンドで、この出力に変える」を書きます（[ビルドの仕様](../specs/build.md#カスタムルール)）。GLSL のシェーダーを glslc で SPIR-V にするなら、次のとおりです。

```toml
[[build.rule]]
inputs = ["shaders/*.glsl"]
command = ["glslc", "-fshader-stage=frag", "{in}", "-o", "{out}", "-MD", "-MF", "{depfile}"]
outputs = ["shaders/{stem}.spv"]
```

| 項目 | 書くもの |
|---|---|
| `inputs` | 変えるファイルの glob。プロジェクトのルートからのパスで、書き方は `[fmt] exclude` と同じ（`*`、`**`、`?`） |
| `command` | 入力 1 つごとに実行するコマンド。シェルを通さず、配列の要素 1 つが引数 1 つになる |
| `outputs` | 入力 1 つごとに作るファイル。ルールの生成先のディレクトリからのパス |

ルールは、いつものビルドの中で実行されます。`-v` を付けると、実行したコマンドが見えます。

```sh
cuno build -v
```

```text
   Compiling game v0.1.0 (msvc 19.52.37029)
     Running `C:\VulkanSDK\1.4.341.1\Bin\glslc.exe -fshader-stage=frag shaders/solid.frag.glsl -o target/debug/gen/game/shaders/solid.frag.spv -MD -MF target/debug/gen/game/shaders/solid.frag.spv.cuno-deps`
     ...
```

- ルールは、そのパッケージのどのコンパイルよりも先に実行されます。`build`・`run`・`test`・`check`・`lint` がルールを実行し、`fmt` は実行しません。
- コマンドはプロジェクトのルートで実行され、環境はビルドと同じです（MSVC なら Visual Studio の環境）。
- プログラムの名前（`glslc`）は `PATH` から探します。`/` か `\` を含むならプロジェクトのルートからのパスです。

## プレースホルダ

`command` と `outputs` の中の `{...}` は、入力ごとに置き換わります（[ビルドの仕様](../specs/build.md#カスタムルール)）。

| プレースホルダ | 置き換わるもの | 例（入力が `shaders/ui/solid.frag.glsl`） |
|---|---|---|
| `{in}` | 入力のパス | `shaders/ui/solid.frag.glsl` |
| `{stem}` | ファイル名から最後の拡張子を除いたもの | `solid.frag` |
| `{dir}` | 入力のディレクトリ | `shaders/ui` |
| `{out}` | 出力のパス（`outputs` が 1 つのときだけ） | `target/debug/gen/game/...` |
| `{gendir}` | ルールの生成先のディレクトリ | `target/debug/gen/game` |
| `{depfile}` | 依存ファイルのパス（下記） | |
| `{{` と `}}` | `{` と `}` そのもの | |

パスは、プロジェクトのルートからの相対パスで、区切りは `/` です。`outputs` で使えるのは `{stem}` と `{dir}` だけです。

## 生成先と、作ったファイルの使われ方

作ったファイルは `target/<プロファイル>/gen/<パッケージ名>/` に置かれ、`cuno clean` で消えます。ルールを変えたり入力を消したりして作らなくなったファイルは、次のビルドの前に消されます。古い生成物が残って紛れ込むことはありません（[ビルドの仕様](../specs/build.md#カスタムルール)）。

- 作ったものが C/C++ のソース（`.c`・`.cpp`・`.cc`・`.cxx`）なら、パッケージのソースとしてコンパイルされます。
- 生成先のディレクトリは、インクルードパスに足されます。作ったヘッダは `#include "greeting.h"` で読めます。ライブラリなら、それを使うパッケージからも読めます。
- それ以外（`.spv` など）は、生成先に作られるだけで、ビルドには使われません。
- あるルールの出力を、別のルールの入力にはできません。`inputs` は出力先の中のファイルに当たらず、ルールどうしの順は決まっていません。

データファイルをヘッダに埋め込むルールは、たとえば次のとおりです。`tools/embed.py` は、ファイルの中身をバイトの配列にしたヘッダを書く、プロジェクトに置いたスクリプトです。

```toml
[[build.rule]]
inputs = ["data/*.txt"]
command = ["python", "tools/embed.py", "{in}", "{out}", "{stem}"]
outputs = ["{stem}.h"]
```

作ったヘッダは、インクルードパスを足さなくても、そのまま読めます。

```cpp
#include <iostream>

#include "greeting.h"

int main() {
    std::cout.write(reinterpret_cast<const char*>(greeting), sizeof greeting);
    return 0;
}
```

## 変わったときだけ動く

ルールも、コンパイルと同じく、変わったときだけ実行されます。コマンド、入力、`{depfile}` に書かれたファイルが前回と同じで、出力がすべてあれば実行しません（[ビルドの仕様](../specs/build.md#カスタムルール)）。

- `{depfile}` は、コマンドが読んだファイル（シェーダーの `#include` など）を Makefile の形で書く場所です。glslc の `-MD -MF`、GCC や Clang の `-MD -MF` がこの形を書きます。書けば、それらの変更でもルールが動きます。
- `{depfile}` をコマンドに渡したのに書かれなかったときは、何を読んだか分からないので、そのルールは毎回動きます。
- コマンドのプログラム自体を入れ替えたこと（glslc の更新）は見ません。そのときは `cuno clean` してからビルドします。

## 書き間違えたとき

ルールを書き間違えたまま黙って何もしないことがないように、cuno はルールの誤りをエラーにします（[ビルドの仕様](../specs/build.md#カスタムルール)）。

- `inputs` のパターンが 1 つのファイルにも当たらない、プログラムが見つからない、2 つの出力が同じファイルになる、などは、何も実行せずにエラー（終了コード 3）になります。
- コマンドが成功したのに、書いた出力のどれかを作らなかったときは、`the rule for <入力> did not write <出力>` のエラー（終了コード 1）になります。

## OS やプロファイルごとのルール

`[platform.<OS>.build]` と `[profile.<name>.build]` の下にもルールを書けます。`[build]` のルールに足されます（[ビルドの仕様](../specs/build.md#カスタムルール)）。たとえば、Windows でだけ HLSL のシェーダーを dxc でコンパイルするルールは、次のとおりです。

```toml
[[platform.windows.build.rule]]
inputs = ["shaders/*.hlsl"]
command = ["dxc", "-T", "ps_6_0", "-E", "main", "{in}", "-Fo", "{out}"]
outputs = ["shaders/{stem}.cso"]
```

## 依存のパッケージのルール

依存のパッケージにルールがあるときは、自分の `Cuno.toml` でその依存に `allow-build = true` を書いたときだけ実行されます。書かなければ、何も実行せずにエラーになります。ルールは任意のプログラムを実行できるので、取ってきたパッケージが黙ってプログラムを動かさないようにするためです（[ビルドの仕様](../specs/build.md#カスタムルール)）。

```toml
[dependencies]
shaders = { git = "https://github.com/example/shaders.git", tag = "v1.0", allow-build = true }
```

## 予定

- ルールで書けない処理のための Lua のビルドスクリプト: 予定（時期未定、#489）。
