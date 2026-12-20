# 既存のビルドツールの不満に、cuno はどう答えるか

CMake・build2・xmake・cabin・Conan・Meson・Bazel の不満と問題を、cuno が解決すべき問題として受け止め、cuno がどうするかをまとめる。不満そのものの証拠は、ツールごとの調査に置き、ここでは繰り返さない。

- 調査日: 2026-12-20。
- 調査バージョン: cuno v0.7.0 の後の main（M11 の作業中）。
- 不満の証拠は [pains/](pains/README.md) にある: [CMake](pains/cmake.md)・[build2](pains/build2.md)・[xmake](pains/xmake.md)・[cabin](pains/cabin.md)・[Conan](pains/conan.md)・[Meson と Bazel](pains/meson-bazel.md)。証拠の書き方と、ツールをまたいだ傾向も [pains/README.md](pains/README.md) にある。
- 「cuno の答え」は、仕様に書いてあるものを仕様へのリンクで示す。仕様にないものは、そう書く。

状態の書き方は次のとおり。

| 状態 | 意味 |
|---|---|
| 解決済み | 仕様に書かれ、実装されている |
| 予定 | issue がある、またはロードマップに載っている |
| 未対応 | 仕様にも issue にもない |
| 解決しない | cuno の方針として採らない。理由を書く |

## 成功と報告して、間違っている

4 つのツールで最も重い不満は、書けないことではなく、成功と報告しながら違うことをすることだった（[pains/README.md](pains/README.md#全体の傾向)）。cuno はこれを最も重い失敗として扱う（[concept.md](../ja/concept.md) 原則 9）。

| 不満 | cuno の答え | 状態 |
|---|---|---|
| CMake: 未定義の変数は空になる。`::` のない打ち間違いはリンカのフラグになる。`set(CACHE)` は既存の値を上書きしない（[cmake.md](pains/cmake.md#黙って間違える)） | 設定は変数のない TOML の宣言だけで、毎回 `Cuno.toml` から読む。既知のキーに近い打ち間違いはエラー、そのほかの未知のキーは警告（[manifest.md](../ja/specs/manifest.md)「未知のキー」）。`links` に `.lib` を付けるとエラー | 解決済み |
| CMake: `file(GLOB)` は新しいファイルを拾わない。xmake: 一致しない `add_files` は警告だけで成功する（[xmake.md](pains/xmake.md#動かして確かめたこと)） | ソースは毎回 `src/` などから集める。カスタムルールの `inputs` が 1 つのファイルにも一致しなければエラー（[build.md](../ja/specs/build.md)「カスタムルール」） | 解決済み |
| xmake: コンパイラが受け付けないと判断したフラグを、黙って落とす（[xmake.md](pains/xmake.md#書いたフラグが黙って消える)） | `flags`・`link-flags` はそのまま渡し、確かめて落とすことはしない（[manifest.md](../ja/specs/manifest.md)）。抽象化した設定は、コンパイラごとの対応表で決まった引数になる（[build.md](../ja/specs/build.md)「設定とフラグの対応」） | 解決済み |
| build2: 非標準の構成で、依存のバージョンの制約の外のものを選ぶ（[build2.md](pains/build2.md#依存のバージョンの制約が守られない場合がある)）。xmake: 推移的な依存が 2 つのバージョンに分かれる（[xmake.md](pains/xmake.md#依存とパッケージ)） | 依存のグラフ全体で 1 ライブラリ 1 バージョンに解決し、両立しなければ、どの依存同士が衝突したかを示してエラー（[dependencies.md](../ja/specs/dependencies.md)「バージョン」） | 解決済み |
| build2: ロックファイルの記述が文書の間で食い違う（[build2.md](pains/build2.md#ロックファイルの状態が文書の間で食い違う)） | 依存のあるパッケージでは `Cuno.lock` を書き、Git の依存はコミットを、URL の依存はハッシュを記録する（[dependencies.md](../ja/specs/dependencies.md)「`Cuno.lock`」） | 解決済み |
| cabin: 書き直した port が、上流のフラグを再現しない（[cabin.md](pains/cabin.md#既存のライブラリは書き直した-port-だけで上流と同じものにならない)） | 既存のライブラリは、上流のビルドをレシピに従って裏で呼ぶ。レシピは `CMAKE_` の設定を書けず、cuno が渡した設定を上書きできない（[dependencies.md](../ja/specs/dependencies.md)「インデックスとレシピ」） | 解決済み |
| xmake: C++20 モジュールのインターフェースを 2 つ定義しても成功する（[xmake.md](pains/xmake.md#c20-モジュール)） | cuno はモジュールに対応しておらず、仕様もまだない | 予定（[#874](https://github.com/itsakeyfut/cuno/issues/874) の実験） |

## 差分ビルドを信用できない

| 不満 | cuno の答え | 状態 |
|---|---|---|
| xmake: 同じ秒に変えたソースを再ビルドしない、構成の変更で依存のターゲットが最新とみなされる、共有ライブラリの依存がリンクの入力に入らない（[xmake.md](pains/xmake.md#差分ビルドが成功と報告して古いものを使う)） | コマンドライン（コンパイラの場所とバージョン、cuno が組み立てる `INCLUDE` などの環境変数を含む）と、入力ごとの更新時刻・サイズ・内容のハッシュを記録して判定する。ファイルシステムの時計の刻みも扱う。リンクの入力には依存のライブラリのファイルを含む（[build.md](../ja/specs/build.md)「変更の判定」） | 解決済み。ただし、記録の後に更新時刻もサイズも同じまま中身だけを書き換えた入力は見逃す（仕様に明記） |
| xmake: 内容のハッシュは I/O が重いとして採らない（[xmake.md](pains/xmake.md#差分ビルドが成功と報告して古いものを使う)） | 更新時刻かサイズが違うときだけハッシュを計算する（同上） | 解決済み |
| xmake: VS を更新したら `xmake global --clean` が要る（[xmake.md](pains/xmake.md#windows-でvisual-studio-と-msvc-の見つけ方が壊れる)）。CMake: ジェネレータを変えるにはビルドディレクトリを消す（[cmake.md](pains/cmake.md#configure-と-build-の分離キャッシュの扱い)） | 構成の段階もキャッシュもない。コンパイラは毎回見つけ、ツールセットや SDK の更新は記録した環境変数の違いとして分かる（[build.md](../ja/specs/build.md)「変更の判定」） | 解決済み |
| cabin: C++ 実装の時代の、ヘッダの変更を拾わない不具合（[cabin.md](pains/cabin.md#c-実装の時代のビルドの正しさの問題)） | ヘッダの依存はコンパイラから取る。初めて・何も変えない・1 つ変える・`cuno clean` の一生を、ビルドの方式ごとにテストで通す（[roadmap.md](../ja/roadmap.md) M10） | 解決済み |
| どのツールでも、なぜ再ビルドしたか（しなかったか）が見えない | 判断の理由を表示する | 予定（[#1044](https://github.com/itsakeyfut/cuno/issues/1044)） |

## 設定の言語と、覚えること

| 不満 | cuno の答え | 状態 |
|---|---|---|
| CMake: すべてが文字列、関数は値を返さない、スコープ、generator expression（[cmake.md](pains/cmake.md#言語そのもの)） | 設定は TOML の宣言。条件は `[platform.<OS>.build]`・`[profile.<名前>.build]` などの名前の付いた表で書き、式の言語を持たない（[manifest.md](../ja/specs/manifest.md)） | 解決済み |
| xmake: Lua と DSL が混ざる（[xmake.md](pains/xmake.md#20232024-年の不満)） | 宣言 → カスタムルール → Lua の 3 段で、上の段で書けるものは上の段で書く。Lua はまだない（[build.md](../ja/specs/build.md)「カスタムビルド処理（3 層構造）」） | 解決済み |
| build2: 概念が多く、構成とディレクトリのモデルが独特（[build2.md](pains/build2.md#概念が多く最初から難しい)） | コマンドと設定を cargo に揃える。`cuno new` の直後は 1 行も書かずにビルド・実行・テストできる（[concept.md](../ja/concept.md) 原則 1・3） | 解決済み |
| cabin: 言語のバージョンやソースをすべて明示させる（[cabin.md](pains/cabin.md#書くことと覚えることが多い)） | 既定値で動く。既定は C++20 / C17（[concept.md](../ja/concept.md) 原則 3・6） | 解決済み |
| CMake: 書き方が多く、古い書き方が残る。4.0 で古いバージョンとの互換を外し、多くのパッケージが壊れた（[cmake.md](pains/cmake.md#同じことを書く方法が多く古い書き方が残る)） | 1.0 以降は `Cuno.toml` の後方互換を保証する（[distribution.md](../ja/specs/distribution.md)） | 予定（1.0 から） |
| CMake: プリセットが複雑で、IDE ごとに読み方が違う（[cmake.md](pains/cmake.md#プリセットが複雑でide-ごとに読み方が違う)） | プロファイル（`inherits`）・`[alias]`・`.cuno/config.toml` の重ね合わせ。どの層が勝つかは 1 ページにまとめる（[manifest.md](../ja/specs/manifest.md)「設定の重ね合わせ」） | 解決済み |
| エディタで `Cuno.toml` を補完・検証できない。AI が存在しない構文を書く（[xmake.md](pains/xmake.md#文書と知識) の xmake の例） | `Cuno.toml` の JSON Schema を配る | 予定（[#1045](https://github.com/itsakeyfut/cuno/issues/1045)） |

## 依存とパッケージ

| 不満 | cuno の答え | 状態 |
|---|---|---|
| CMake: 依存の管理が外にあり、vcpkg・Conan・FetchContent との継ぎ目で痛む（[cmake.md](pains/cmake.md#依存の管理が-cmake-の外にあり継ぎ目で痛む)） | `[dependencies]` と `cuno add` が本体にある。Git・URL・パスとレシピ（[dependencies.md](../ja/specs/dependencies.md)） | 解決済み |
| cabin: 公開の依存を取れず、Git の依存もない（[cabin.md](pains/cabin.md#公開の依存を誰も取れないgit-の依存もない)） | Git・URL・パスの依存と、レシピのインデックス（同上） | 解決済み |
| build2: 上流のビルドを包めず、依存はすべて移植が要る（[build2.md](pains/build2.md#上流のビルドを包めず依存はすべて移植が要る)） | レシピは上流のビルド（CMake）を呼ぶ（同上） | 解決済み |
| パッケージの数（xmake 2045、build2 656、cabin の port 1,186 に対し、cuno のレシピは十数個） | レシピのない CMake のプロジェクトを、そのまま依存にする | 予定（[#1047](https://github.com/itsakeyfut/cuno/issues/1047)）。レシピはマイルストーンごとに足す（[roadmap.md](../ja/roadmap.md)「レシピの候補」） |
| xmake: 下流が `find_package` で使えないことが、CMake に移る理由になった（[xmake.md](pains/xmake.md#cmake-に移る理由)） | ライブラリを CMake と pkg-config から使えるファイルを書き出す | 予定（[#1046](https://github.com/itsakeyfut/cuno/issues/1046)、[#866](https://github.com/itsakeyfut/cuno/issues/866) の後） |
| 既存の CMake のプロジェクトを移すとき、書き直しが要る（[cmake.md](pains/cmake.md#同じことを書く方法が多く古い書き方が残る)） | 移行ガイドに、CMake の書き方との対応表がある（「対応なし」の行を含む）。CMake のプロジェクトから、CMake が計算した結果（File API）をもとに最初の `Cuno.toml` を作る | 予定（[#1049](https://github.com/itsakeyfut/cuno/issues/1049)） |

## Windows とツールチェーン

| 不満 | cuno の答え | 状態 |
|---|---|---|
| CMake: Ninja と MSVC を使うには、開発者プロンプトで環境を整える（[cmake.md](pains/cmake.md#windows-で-ninja-を使うと環境を自分で整える)） | `vcvars64.bat` を使わず、ツールセットと Windows SDK のディレクトリから環境を組み立てる（[toolchain.md](../ja/specs/toolchain.md)） | 解決済み |
| xmake: 環境変数が長いと VS の検出が壊れる、別の MSVC を選ぶ、VS 2026 の場所を誤る（[xmake.md](pains/xmake.md#windows-でvisual-studio-と-msvc-の見つけ方が壊れる)） | vswhere だけで探す。複数あれば、バージョンの制約を満たす最新を選び、プレビューは選ばない（同上） | 解決済み |
| build2: Windows は後回し、Preview の MSVC を選ぶ、韓国語の Windows でバージョンの読み取りに失敗（[build2.md](pains/build2.md#windows-は後回しになりやすい)） | Windows が第一の対象。出力の言語に依存しない仕組みと、CP932 の扱い（[concept.md](../ja/concept.md) 原則 8、[toolchain.md](../ja/specs/toolchain.md)） | 解決済み |
| cabin: Windows では MSVC 以外が best-effort（[cabin.md](pains/cabin.md#windows-とツールチェーンの幅が狭い)） | Windows で MSVC・clang・clang-cl・GCC を平等に扱う（[toolchain.md](../ja/specs/toolchain.md)） | 解決済み |
| cabin: フラグの逃げ道が狭い。CMake でも、特定のソースだけに違うフラグを付けることは多い（[cabin.md](pains/cabin.md#コンパイラとリンカのフラグの逃げ道が狭い)） | パッケージ全体の `flags` はある。ファイルごと・パターンごとのフラグを、名前の付いた閉じた表で書く。一致するファイルが 0 件のパターンはエラー | 予定（[#1048](https://github.com/itsakeyfut/cuno/issues/1048)） |

## エディタと開発ツール

| 不満 | cuno の答え | 状態 |
|---|---|---|
| CMake: compile_commands.json と clang-tidy は Makefile と Ninja のジェネレータだけ、整形の仕組みはない、テストは別コマンド（[cmake.md](pains/cmake.md#ツール連携がジェネレータで欠ける)） | `cuno fmt`・`cuno lint`・`cuno test` が本体にあり、compile_commands.json はいつも書く（[dev-tools.md](../ja/specs/dev-tools.md)、[build.md](../ja/specs/build.md)） | 解決済み |
| build2: IDE のプロジェクトを作らない、fmt と lint がない（[build2.md](pains/build2.md#ide-とエディタの連携が遅れていた)） | `cuno ide vs`・`cuno ide vscode` と、本体の `cuno fmt`・`cuno lint`（[commands.md](../ja/specs/commands.md)、[dev-tools.md](../ja/specs/dev-tools.md)） | 解決済み |
| xmake: MSVC のプロジェクトから clang 系のツールが読める compile_commands.json を作れない（[xmake.md](pains/xmake.md#エディタとの連携)） | clang 系のツールが読む形に書き換えて書く（[build.md](../ja/specs/build.md)「出力」） | 解決済み |

## 出力と診断

| 不満 | cuno の答え | 状態 |
|---|---|---|
| xmake: 警告の出力を切り詰める、最新だった手順の警告は見えない（[xmake.md](pains/xmake.md#出力が切り詰められる隠れる)） | 出力はそのまま表示し、最新だった手順の警告も記録から表示する（[commands.md](../ja/specs/commands.md)「形式」） | 解決済み |
| xmake: 失敗したコマンドは `-v` を付けないと見えない（同上） | 失敗した手順のコマンドを、`-v` なしでも示す | 予定（[#1043](https://github.com/itsakeyfut/cuno/issues/1043)） |
| build2: 分かりにくいエラー、`b` が落ちる（[build2.md](pains/build2.md#エラーメッセージが分かりにくい落ちる)） | エラーは直すべきことを示し、終了コードで種類を分ける（[commands.md](../ja/specs/commands.md)「終了コード」） | 解決済み |

## 速さ

| 不満 | cuno の答え | 状態 |
|---|---|---|
| CMake: configure が遅い（[cmake.md](pains/cmake.md#configure-が遅い)）。xmake: 構成と起動が遅かった（[xmake.md](pains/xmake.md#構成と起動の遅さ)） | 構成の段階がない | 解決済み |
| build2: 既定では Ninja よりやや遅い（[build2.md](pains/build2.md#速度既定の設定では-ninja-よりやや遅い)） | Ninja と同じ速さを完了条件にする。届かなければ Ninja を使う（[roadmap.md](../ja/roadmap.md) M11） | 予定（M11） |

## C++20 モジュールとクロスコンパイル

| 不満 | cuno の答え | 状態 |
|---|---|---|
| CMake・build2・xmake のモジュールの制限と不具合（[cmake.md](pains/cmake.md#c20-モジュールの対応に制限がある)、[build2.md](pains/build2.md#c20-モジュールは有効化が要り実験的とされる)、[xmake.md](pains/xmake.md#c20-モジュール)） | cuno は対応していない。モジュールの一覧を書かずに使えるかを実験する | 予定（[#874](https://github.com/itsakeyfut/cuno/issues/874)） |
| クロスコンパイル（cuno に欠けている） | `--target` と Android・WebAssembly | 予定（[#619](https://github.com/itsakeyfut/cuno/issues/619)） |

## Conan と Meson の不満

| 不満 | cuno の答え | 状態 |
|---|---|---|
| Conan: 設定で指定したツールを使わず、自前のものを黙って取得する（[conan.md](pains/conan.md#設定と違うツールを黙って取得する)） | レシピのビルドに使う CMake と Ninja は cuno が取得する。CMake の設定を変える環境変数はレシピのビルドから除き、除く（[dependencies.md](../ja/specs/dependencies.md)「ビルド」）。除いたことを警告するのは、子プログラムの環境を決める 1 つの関数である（[architecture.md](../ja/specs/architecture.md)） | 解決済み |
| Conan: CMake との継ぎ目で、推奨の道が複数ある（[conan.md](pains/conan.md#cmake-との継ぎ目で痛む)） | 依存の管理とビルドが 1 つのツールにあり、継ぎ目がない | 解決済み |
| Meson: 唯一の逃げ道 `custom_target` の摩擦。シェルの `&&`、1 つのコマンド、実行されないのに成功（[meson-bazel.md](pains/meson-bazel.md#meson-唯一の逃げ道に摩擦が集まる)） | カスタムルールのコマンドは引数の配列で、シェルを通さない。宣言した出力が作られなければエラー。`inputs` のパターンが 0 件ならエラー（[build.md](../ja/specs/build.md)「カスタムルール」） | 解決済み |
| Bazel: C++ のツールチェーンの設定が最難関（[meson-bazel.md](pains/meson-bazel.md#bazel-宣言で書けるがツールチェーンの設定が最難関)） | コンパイラは cuno が見つけ、利用者はツールチェーンを書かない（[toolchain.md](../ja/specs/toolchain.md)） | 解決済み |

## 層を足すときに守る規則

ツールをまたいで最も重い不満は、黙って間違う経路だった（[pains/README.md](pains/README.md#全体の傾向)）。cuno が書き方の層を足すときは、表現力ではなく、各入口で「0 件」「出力なし」「上書き」「判定から漏れた入力」がエラーになるかを比べる。2026-11 の調査で決めた規則と、今の状態は次のとおり。

**1 層目（`Cuno.toml` の宣言）。** 条件は `[platform.<OS>.build]` と `[profile.<名前>.build]` などの、名前の付いた閉じた表に限り、`cfg(...)` のような式は入れない。Bazel の `select()` のうち宣言と相性のよい部分と、Meson の「関数もループもない」という線を合わせたものである（[meson-bazel.md](pains/meson-bazel.md)）。この線を守っている間、失敗は、利用者が読めるメッセージの範囲に収まる。ファイルごとのフラグも、この形（グロブに対する名前の付いた上書きの表、0 件ならエラー）で設計する（[#1048](https://github.com/itsakeyfut/cuno/issues/1048)）。

**2 層目（`[[build.rule]]`）。** Meson の `custom_target` の摩擦を、設計の確認項目にした。コマンドは引数の配列でシェルを通さない、宣言した出力が作られなければエラー、`inputs` が 0 件ならエラー（`allow-empty` を除く）と、仕様で決まっている（[build.md](../ja/specs/build.md)「カスタムルール」）。

**3 層目（Lua、まだない）。** xmake から学べる費用は 3 つある。評価の段階と順序を文書にしないと、逃げ道が当て推量になる。スクリプトをターゲットごと・ルールごとに評価すると、構成の時間を支配する（xmake #6775）。API が変わると、自作のツールチェーンがパッチのリリースで壊れる（xmake #7532）。仕様は、API をバージョン付きで出すことを決めている（[build.md](../ja/specs/build.md)「カスタムビルド処理（3 層構造）」）。評価の順序を「設定の重ね合わせ」と同じページに書くこと、スクリプトが宣言を黙って上書きしたらエラーにすることは、まだ決まっておらず、仕様の「未決」に挙がっている（同「未決」）。スクリプトから組み込みの処理を使い直せるようにすることも、設計のときに考える（[#489](https://github.com/itsakeyfut/cuno/issues/489)）。

**学ぶことを小さく保つ。** 証拠が支えるのは、最初の成功より前に新しい概念を求めないことである。文書は API の一覧より先に、層の重ね合わせと、いつ何が評価されるかを 1 ページで示す。manifest.md の「設定の重ね合わせ」がその形になっている。

**CMake からの対応表。** 自動の変換器ではなく、「CMake で X と書いていた → `Cuno.toml` では Y」という課題ごとの表にし、対応のない概念には「対応なし、代わりに Z」の行を書く。どのツールも公式の対応表を持っていない（[cmake.md](pains/cmake.md#cmake-から移る道が細い)）。移行のガイドに、この形の表がある（[migration.md](../ja/guides/migration.md)）。CMake の計算した結果から最初の `Cuno.toml` を作る道は [#1049](https://github.com/itsakeyfut/cuno/issues/1049) にした。対応表の `find_package` の行は、cuno ができることの範囲（レシピとシステムのライブラリ）を正直に書く。そうしないと、利用者は途中で気づくことになる。なお、cuno 自身の出力で CMake の名前を出さない規則（[commands.md](../ja/specs/commands.md)）は出力についての規則で、利用者向けの文書の対応表とは衝突しない。

## cabin との違いと、取り入れるもの

cabin は、同じ利用者を取り合う正面からの競合である（[cabin.md](pains/cabin.md#cabin-の設計)）。

| 観点 | cabin | cuno |
|---|---|---|
| 既存のライブラリ | ソースの一覧に書き直す（ports）。上流のビルドは呼ばない | レシピに従い、ライブラリ自身のビルド（CMake など）を裏で呼ぶ（[dependencies.md](../ja/specs/dependencies.md)） |
| 書き直しの忠実さ | 40 の port が上流のフラグを再現しないと書く | 上流のビルドを使うので、上流のフラグを落とさない。ただし、コンパイラ・ランタイム・構成（RelWithDebInfo）は cuno がそろえる（[dependencies.md](../ja/specs/dependencies.md)「ビルド」） |
| 始め方 | ターゲット・ソース・言語のバージョンを明示する | `src/` を拾い、既定値で動く。`cuno new` の直後は 1 行も書かない |
| Windows | MSVC が既定。ほかは best-effort | MSVC・clang・clang-cl・GCC を平等に扱う。CP932、ASCII でないパス、パスの長さの検査まで扱う |
| ビルドの実行 | Ninja（別に入れる） | 自前のエンジン。単一のバイナリで完結（[build.md](../ja/specs/build.md)） |
| 整形・静的解析の設定 | `.clang-format` と `.clang-tidy` をリポジトリに置く | `Cuno.toml` の `[fmt]`・`[lint]` から生成する |
| テスト | 実行ファイルの終了コードで判定する | 同梱のフレームワークで、テストごとに結果を出す |
| 依存 | レジストリ（限定公開）とパス。Git は非対応 | Git・URL・パスと、レシピのインデックス |
| 依存のスクリプト | 許可なしに走る（閉じ込めが前提） | `allow-build` で許したものだけ |
| ライセンス | メタデータとして持つだけ | 表示し、LGPL の静的リンクなどを警告する |

**cuno の弱いところ。** 既存のビルドを呼ぶ道は難しい。コンパイラやランタイム（`/MD`・`/MT`）をライブラリの側にそろえさせること、CMake の設定への翻訳、再現性である。vcpkg と Conan が苦しんでいる場所と同じで、cabin が宣言に書き直す道を選んだのも、この難しさを避けるためと読める。パッケージの数と仕組み（PubGrub の解決、scope 付きの名前、疎なインデックス）も cabin が先行している。ビルドの速さは M11 で示す（[roadmap.md](../ja/roadmap.md)）。

**取り入れるもの。**

| cuno の作業 | 参考にするもの | 状態 |
|---|---|---|
| Lua のビルドスクリプト（[#489](https://github.com/itsakeyfut/cuno/issues/489)） | 閉じ込めの設計（環境変数を消す、書き込み先を実行ごとの専用ディレクトリに限る、Windows は AppContainer とジョブオブジェクト）と、cabin が自ら書いた Windows での限界。再実行の判定（`rerun-if-changed` とキー）。cuno は `allow-build` の許可と閉じ込めを併用できる | 予定 |
| レシピ（[#490](https://github.com/itsakeyfut/cuno/issues/490)） | 宣言に書き直す道との併用。上流の固定、生成済みのファイルのコピー、ずれを許さないパッチ、プラットフォームごとのソースの宣言。小さいライブラリは宣言で、CMake で重いものは上流のビルドで、という使い分け。cabin の ports（Apache-2.0）の宣言を、レシピの材料として読めるか | M7 で取り入れた範囲は完了。宣言に書き直す道と、ports を材料にすることは、採っていない |
| ツールチェーン | vcvars を走らせずに MSVC を見つける方式（レジストリと COM）、並列のコンパイルで PDB を取り合わない `/Z7`、`VSLANG=1033`（[cabin.md](pains/cabin.md#cabin-の設計)） | cuno は vswhere とディレクトリから環境を組み立てる（[toolchain.md](../ja/specs/toolchain.md)）。ほかは比べていない |
| レシピのインデックス（[#491](https://github.com/itsakeyfut/cuno/issues/491)） | パッケージごとの JSON、疎な HTTP、scope 付きの名前、PubGrub による解決、バージョンを変えずに作り直したものの区別 | M7 で完了 |
| features（[#492](https://github.com/itsakeyfut/cuno/issues/492)） | 足し合わせる方式、`dep:x`、`x/feat` | M7 で完了 |
| vendor（[#493](https://github.com/itsakeyfut/cuno/issues/493)） | `vendor/` をファイルのレジストリとして置き、オフラインで使う方式 | M7 で完了 |
| 設定の共有・ワークスペース（[#497](https://github.com/itsakeyfut/cuno/issues/497)） | 項目ごとに選んで継承する方式と、上の階層のルートを信用する前の確かめ方 | M9 で完了 |
| コマンド | `explain`（[#1044](https://github.com/itsakeyfut/cuno/issues/1044)）、`metadata`、`test --junit`・時間制限、補完と man ページの生成 | `metadata`・`--junit`・時間制限は完了（[commands.md](../ja/specs/commands.md)）。`explain` は予定。補完と man ページは未定 |

**取り入れないもの。**

- **依存のスクリプトを許可なしに走らせること。** cuno は、閉じ込めを入れても `allow-build` の許可を残す。閉じ込めの限界を、利用者の明示の許可で補う。
- **言語のバージョンやソースをすべて明示させること。** cuno は既定値で動くことを選んでいる（[concept.md](../ja/concept.md) 原則 3）。
- **Ninja を前提にすること。** 単一のバイナリで完結する（原則 7）。Ninja はバックエンドとして足す余地を残している（[roadmap.md](../ja/roadmap.md)「将来の検討事項」）。

## プロジェクトの持続性

| 不満 | cuno の答え | 状態 |
|---|---|---|
| xmake と cabin は、ほぼ一人の保守者に頼る（[cabin.md](pains/cabin.md#一人の保守者外からの貢献を受けない変化が速い)、[xmake.md](pains/xmake.md#20232024-年の不満)） | cuno も一人の保守者のプロジェクトで、同じ弱点を持つ。仕様をすべて公開し、貢献を歓迎すると README に書いているが、それで解決したとは言えない | 解決しない（今は。採用が進んだら考える） |

## まとめ

- 4 つのツールの最も重い不満（成功と報告しながら間違う）には、cuno の仕様がすでに答えている。これを示すことが、cuno の一番の差別化になる。
- 弱いのは、依存の数と、CMake の世界とのつながり（下流が CMake から使う、CMake のライブラリをそのまま使う、CMake のプロジェクトから移る）。
- 未対応だった 2 つ（ファイルごと・パターンごとのフラグと、CMake のプロジェクトから `Cuno.toml` を作る道）は、[#1048](https://github.com/itsakeyfut/cuno/issues/1048)・[#1049](https://github.com/itsakeyfut/cuno/issues/1049) にした。
