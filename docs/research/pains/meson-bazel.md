# Meson と Bazel の不満と問題

- 調査日: 2026-11（2026-12-20 に `build-tool-complaints.md` から移した。内容は移したときに見直していない）。
- 調査バージョン: 記録していない。Bazel は 7 と 8 の文書を読んだ。
- 証拠の書き方は [README.md](README.md#証拠の書き方) のとおり。

Meson は、宣言を中心にする点で cuno に最も近い前例である。Bazel は、ほぼすべてを宣言で書けるが、その費用が際立つ。

## Meson: 唯一の逃げ道に摩擦が集まる

Meson の言語は「intentionally not Turing complete」で、利用者の定義する関数と一般のループを禁じ、複雑な処理は外部のスクリプトに追い出す ([Meson FAQ](https://mesonbuild.com/FAQ.html))。グロブも「cannot be made both reliable and fast」として禁じている（同 FAQ）。PCH ([Precompiled headers](https://mesonbuild.com/Precompiled-headers.html)) とユニティビルド ([Unity builds](https://mesonbuild.com/Unity-builds.html)) は宣言で書ける。

利用者の摩擦は、唯一の逃げ道である `custom_target` に集まっている。

- 1 つのターゲットにつき、コマンドは 1 つだけ ([Custom build targets](https://mesonbuild.com/Custom-build-targets.html))。
- シェルを通さないため、`&&` が Windows で失敗する ([gtk-rust-template #46](https://gitlab.gnome.org/World/Rust/gtk-rust-template/-/issues/46))。
- 出力はビルドディレクトリにしか置けない ([meson #5434](https://github.com/mesonbuild/meson/issues/5434))。
- コマンドの引数に直接渡したライブラリは、依存として追跡されない ([meson #4892](https://github.com/mesonbuild/meson/issues/4892))。
- コマンドが実行されなかったのに、ビルドはエラーを出さなかったという報告がある ([mesonbuild Google Group](https://groups.google.com/g/mesonbuild/c/LhHq37hWy9A)、日付は未確認)。

拡張できないことを「all hardcoded」と嫌う声もある【逸話】([Fedora devel](https://lists.fedoraproject.org/archives/list/devel@lists.fedoraproject.org/message/BBWXTDVI24PYCDNGRV7RCGXHRJPBYUPN))。ファイルごとのフラグは書けず、別の static_library に分けるのが定石だという点は【未検証の背景知識】。

文書の評判は良く、SciPy は Meson を選んだ理由の 1 つに「great documentation (unlike CMake)」を挙げた ([Quansight Labs](https://labs.quansight.org/blog/moving-scipy-to-meson))。

## Bazel: 宣言で書けるが、ツールチェーンの設定が最難関

- C++ のツールチェーンの設定には `cc_toolchain` と、`CcToolchainConfigInfo` を返す Starlark のルールが要り、action と feature を区別する必要がある ([Bazel C++ Toolchain Configuration](https://bazel.build/docs/cc-toolchain-config-reference?hl=en))。
- チュートリアルは `--crosstool_top` からツールチェーンの解決へと移り変わっている ([current tutorial](https://bazel.build/tutorials/ccp-toolchain-config))。
- Windows の設定は、Bazel 7 と 8、Bzlmod と WORKSPACE で異なる ([Using Bazel on Windows](https://bazel.build/docs/windows))。
- compile_commands.json はネイティブには出ず、第三者の抽出ツールに頼る ([hedronvision](https://github.com/hedronvision/bazel-compile-commands-extractor))。
- HN では、大組織で専門家になるには 3〜5 人の専任が要るという声、約 6 人月の導入という声、専任なしの約 20 人のチームでビルド時間が 92% 減ったという声が並ぶ【逸話】([HN: Bazel 8.0](https://news.ycombinator.com/item?id=42370744))。

一方で、`select()` のように、閉じた集合のプラットフォームの属性で分岐する方式は、宣言のファイルと最も相性がよい。

## まとめ

| テーマ | 痛みの種類 | 根拠の強さ |
|---|---|---|
| Meson: `custom_target` の摩擦 | 書けない・黙って間違える（実行されないコマンド） | 中（issue と公式文書、報告 1 件は日付未確認） |
| Meson: ファイルごとのフラグが書けない | 書けない | 弱い（未検証の背景知識） |
| Bazel: ツールチェーンの設定 | 学ぶことが多い | 強い（公式文書） |
| Bazel: compile_commands.json がない | 手間 | 中 |
| Bazel: 導入と維持の人の費用 | 手間 | 弱い（逸話） |
