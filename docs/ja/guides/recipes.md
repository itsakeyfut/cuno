# レシピ一覧

このページでは、cuno がレシピを持っているライブラリを一覧にします。表の「名前」を `cuno add` に渡せば、そのライブラリが使えます。使い方は [依存ライブラリとレシピ](dependencies.md#レシピで既存のライブラリを使う) にあります。

レシピは、既存のライブラリをどこから取得し、どうビルドするかを書いたものです。レシピは cuno に同梱されていて、取得しません。新しいライブラリは cuno の更新で届きます（[依存ライブラリの仕様](../specs/dependencies.md#インデックスとレシピ)）。

## 一覧

| 名前 | ライブラリ | 確かめたバージョン | ライセンス | features | 例 |
|---|---|---|---|---|---|
| `box2d` | Box2D: 2D の物理エンジン | 3.2.0 | MIT | — | [examples/c/box2d](https://github.com/itsakeyfut/cuno/tree/main/examples/c/box2d) |
| `catch2` | Catch2: C++ のテストフレームワーク | 3.16.1 | BSL-1.0 | — | [examples/cpp/catch2](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/catch2) |
| `doctest` | doctest: 軽い C++ のテストフレームワーク | 2.5.3 | MIT | — | [examples/cpp/doctest](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/doctest) |
| `entt` | EnTT: エンティティ・コンポーネント・システム | 4.0.0 | MIT | — | [examples/cpp/entt](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/entt) |
| `glfw` | GLFW: ウィンドウと入力 | 3.5.1 | Zlib | — | [examples/c/glfw](https://github.com/itsakeyfut/cuno/tree/main/examples/c/glfw) |
| `glm` | GLM: グラフィックス向けの数学ライブラリ | 1.0.3 | MIT | — | [examples/cpp/glm](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/glm) |
| `googletest` | GoogleTest: C++ のテストフレームワーク | 1.18.0 | BSD-3-Clause | — | [examples/cpp/googletest](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/googletest) |
| `imgui` | Dear ImGui: 即時モードの GUI | 1.93.1 | MIT | `glfw`、`sdl3`、`vulkan` | [examples/cpp/imgui-vulkan](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/imgui-vulkan) |
| `nlohmann_json` | nlohmann/json: JSON の読み書き | 3.12.0 | MIT | — | [examples/cpp/json](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/json) |
| `sdl3` | SDL3: ウィンドウ、入力、音声、描画 | 3.4.22 | Zlib | — | [examples/cpp/sdl3](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/sdl3) |
| `spdlog` | spdlog: ログ | 1.17.0 | MIT | — | [examples/cpp/logging](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/logging) |
| `stb` | stb: 画像の読み込みなどの、ヘッダだけのライブラリ | 0.0.20261119 | MIT OR Unlicense | — | [examples/c/stb](https://github.com/itsakeyfut/cuno/tree/main/examples/c/stb) |
| `tinygltf` | tinygltf: glTF 2.0 の読み込み | 3.1.0 | MIT | — | [examples/c/gltf](https://github.com/itsakeyfut/cuno/tree/main/examples/c/gltf) |
| `vulkan` | Vulkan: Vulkan SDK のヘッダとインポートライブラリ | インストール済みの SDK | Apache-2.0 | — | [examples/cpp/imgui-vulkan](https://github.com/itsakeyfut/cuno/tree/main/examples/cpp/imgui-vulkan) |

- **確かめたバージョン**は、レシピを足したとき（または確かめ直したとき）に、cuno が Windows と Linux のすべてのコンパイラで `cuno add` から `cuno run` まで通したバージョンです。それより新しいバージョンも使えますが、確かめてはおらず、警告もしません（[依存ライブラリの仕様](../specs/dependencies.md#インデックスとレシピ)）。
- stb はリリースを出していないため、cuno がレシピに並べたバージョン（コミットの日付）だけを使えます（同じ節）。
- Vulkan はソースからビルドせず、インストール済みの Vulkan SDK を使います（[依存ライブラリとレシピ](dependencies.md#インストール済みのものを使うvulkan-sdk-など)）。
- features は、そのレシピで選べる機能です。Dear ImGui では、使うバックエンドを選びます（[依存ライブラリの仕様](../specs/dependencies.md#features条件付き機能)）。
- Catch2・doctest・GoogleTest は、`[test] framework` に書いても使えます。そのときは `[dependencies]` に書く必要はありません（[テスト](testing.md#googletestcatch2doctest-を使う)）。
- 例は、そのレシピを使うパッケージです。リポジトリを取得して、その例のディレクトリで `cuno run`（テストフレームワークの例では `cuno test`）を実行すれば動きます。

## 予定

- レシピの追加（SDL_image などの SDL の拡張、fmt、zlib など）: 予定（マイルストーンごとに 5 つほど。[ロードマップ](../roadmap.md#レシピの候補)）。
