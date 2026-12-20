# Conan の不満と問題

- 調査日: 2026-11（2026-12-20 に `build-tool-complaints.md` から移した。内容は移したときに見直していない）。
- 調査バージョン: Conan 2.x（推奨のジェネレータが CMakeConfigDeps に移った 2.25 を含む）。
- 証拠の書き方は [README.md](README.md#証拠の書き方) のとおり。

## CMake との継ぎ目で痛む

正規の流れで有名なパッケージを使うのは簡単だが、痛みは CMake との継ぎ目に集まる。

- issue #17361 は「The documentation is unclear about the preferred way to integrate with CMake」と題し、CMakeDeps・CMakeToolchain・CMake・cmake_layout の使い分けが分からないと訴えた。保守者は 2 つの流れ（Conan が主導するものと、cmake-conan で CMake が主導するもの）を説明した ([conan-io/conan#17361](https://github.com/conan-io/conan/issues/17361))。
- 推奨のジェネレータは 2.25 で CMakeConfigDeps に移った ([Conan CMake tools](https://docs.conan.io/2/reference/tools/cmake.html))。
- レシピの作者の選択が、利用者のビルドを縛る。依存が対応していなければ、CMakeDeps を使わない選択はできない ([SO archive](https://kiwix.lema.org/stackoverflow.com_en_all_2023-11/questions/76222222/conan-2-0-use-cmake-toolchain-generator-without-cmakedeps))。

## 設定と違うツールを、黙って取得する

NixOS の事例では、プロファイルの `platform_tool_requires` に `cmake` と `pkgconf` を挙げたのに、Conan は自前の CMake 3.30.5 と pkg-config を取得し、それが NixOS では動かなかった。投稿者は、設定に従うか、従えないならエラーにすることを期待していた ([NixOS Discourse](https://discourse.nixos.org/t/conan2-on-nixos-is-a-disaster/55231))。設定と違うことを黙って行う型の失敗である。

## 1 から 2 への移行の費用

改行コードがレシピのハッシュに入るため、Windows と Unix でリビジョンが変わる、`imports()` を `generate()` に移す、などの費用が具体的に記録されている ([BIMcollab の移行記](https://ovaar.github.io/blog/conan-2x-migration-lessons-learned))。

## 文書は多いが、推奨の道が複数ある

文書はバージョンごとに大量にある。問題は、推奨の道が複数あり、しかもどれも動くことである（上の #17361）。

## 大規模での利用

「大規模で使われない」は否定されるが、根拠は「Fortune 100 の多く」が使うというベンダー（JFrog）の自己申告や事例紹介が中心で、独立した大企業の事後報告は見つからなかった ([Introducing Conan 2.0](https://blog.conan.io/2023/02/22/Conan-2.0.html)、[ACCU 2025](https://accu.org/video/spring-2025-day-2/rodriguezlosada))。

package_id と互換性に関する近年の不満は、集められていない。

## まとめ

| テーマ | 痛みの種類 | 根拠の強さ |
|---|---|---|
| CMake との継ぎ目 | 学ぶことが多い・手間 | 強い（issue と公式文書） |
| 設定と違うツールの取得 | 黙って間違える | 中（事例 1 件） |
| 1 から 2 への移行 | 手間 | 中（移行記 1 件） |
| 推奨の道が複数ある | 学ぶことが多い | 中 |
