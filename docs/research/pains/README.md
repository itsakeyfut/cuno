# 既存のビルドツールの不満と問題

C/C++ のビルドツールに対する不満と問題を、ツールごとに出典つきで記録する。ここには不満の証拠だけを置く。cuno がそれにどう答えるかは [cuno-answers.md](../cuno-answers.md) にまとめる。

| 文書 | 対象 |
|---|---|
| [cmake.md](cmake.md) | CMake。CMake から移るときの問題を含む |
| [build2.md](build2.md) | build2 |
| [xmake.md](xmake.md) | xmake |
| [cabin.md](cabin.md) | cabin（旧 Poac）。設計の分析を含む |
| [conan.md](conan.md) | Conan |
| [meson-bazel.md](meson-bazel.md) | Meson と Bazel |

## 証拠の書き方

- 取得したページ・issue・一次資料・保守者の発言で確かめたものは、事実として書き、リンクを付ける。
- 具体性のない意見や個人の体験談には【逸話】を付ける。
- 確かめられなかったものには「未確認」と書く。調査者の背景知識で、出典を取得していないものには【未検証の背景知識】を付ける。
- 英語の出典は、短い原文を「」で引く。
- 各文書の冒頭に、調査日と調査バージョンを書く。

## 全体の傾向

2026-11 までの調査（CMake・xmake・build2・Conan・Meson・Bazel）と、2026-12-20 の調査（CMake・build2・xmake・cabin）から分かったこと。

- **最も重い不満は、書けないことではなく、成功と報告しながら間違うことだった。** 存在しないファイルのスキップ、フラグの間引き、警告の非表示、コンパイラの更新を無視するキャッシュ、設定に反したツールの取得、実行されないカスタムコマンド、黙って無視されるライブラリがその例である（各ツールの文書の「黙って間違える」の節）。止まる失敗は利用者が気づいて直せるが、黙って間違う失敗は気づかれない。
- **複雑なケースが「不可能」だった例は少ない。** 不満は、逃げ道が見つけにくい、バージョンによって変わる、内部を知らないと使えない、という形を取る（[xmake.md](xmake.md#20232024-年の不満)）。
- **文書の不満は、量ではなく、モデルの説明と道が 1 本であることに向く。** xmake は意味論（実行の順序、依存のモデル）が書かれていない。build2 と Conan は量は足りるが難解で、どの道を選ぶべきか分からない。CMake の文書は「参照であって指南ではない」と言われる（各ツールの文書の「文書」の節）。

### 調査の数字

ISO C++ 開発者調査 2024 では、大きな痛みとして「依存ライブラリの管理」を挙げた回答が **45.43%**、ビルド時間が **42.86%**、「CMake プロジェクトの管理」が **30.38%** だった。ビルドツールの利用率は CMake **83.24%**、Bazel 9.98%、Meson 5.99% である ([CppDevSurvey 2024](https://isocpp.org/files/papers/CppDevSurvey-2024-summary.pdf))。依存の入手方法として最も多いのは「ライブラリのソースを自分のビルドに含める」で、**68.54%** だった（同上。表は崩れた PDF のテキストから整列し直したもので、Conan と vcpkg の列の対応は最も不確か）。この 68.54% は、取り込んだソースを独自のフラグで、警告を切ってビルドする需要が大きいことを示す。2025 年の自由記述の要約で最大の要望は、「Rust's Cargo」のような標準のパッケージ管理とビルドシステムだった ([CppDevSurvey 2025](https://isocpp.org/files/papers/CppDevSurvey-2025-summary.pdf))。

### 大規模なプロジェクトが求めるもの

一次資料で裏付けられた「なぜ複雑な設定が要るか」は 2 件ある。

- Godot は、生成されるファイル（binders）、解析されるファイル（shaders）、カスタマイズ（plugins）のために「complex logic which is easier to write in an actual programming language」が要ると書いている。また開発者は、複数のプラットフォームとターゲットを再設定なしで同時にビルドする必要がある ([Godot 3.1 docs](https://docs.godotengine.org/en/3.1/development/compiling/introduction_to_the_buildsystem.html)、2019 年頃の文書)。
- PostgreSQL は、autoconf の保守の難しさと、再帰 make の「hard to resolve dependency issues and slow builds」を理由に Meson を加え、MSVC 専用のビルドの廃止を計画した ([pgsql-committers](https://www.postgresql.org/message-id/E1obF3v-001S9d-UD%40gemulon.postgresql.org))。ただし autoconf と make は残り、2025-12 にも autoconf の更新が議論されている ([pgsql-hackers](https://www.postgresql.org/message-id/CAJ7c6TMDGXMXPXnEM5yz4%3D4wdYXeVSYswJOeFpspa1bH5xsxNA%40mail.gmail.com))。

2 件に共通するのは、ビルドシステムの選択が最も難しい要求で決まり、移行には何年も 2 つのシステムが並走することである。要求の残りの目録は次のとおり【未検証の背景知識】。コード生成（LLVM の TableGen、Qt の moc・uic・rcc、protobuf）、ファイルごとのフラグ（SIMD のカーネルを `-mavx2` で別にコンパイルする、取り込んだライブラリの警告を切る）、クロスコンパイルとカスタムツールチェーン（Chromium の GN、Android NDK、組み込み）、言語の混在（nasm、CUDA、Rust）、ビルド済みバイナリの依存、プラットフォームで切り替わるソース、PCH とユニティビルド、install と export、IDE 連携。

各ツールがこれらにどう応えるかは、次のとおり（2026-11 時点の調査）。

| 要求 | xmake | build2 | Conan | Meson | Bazel |
|---|---|---|---|---|---|
| カスタムツールチェーン・クロス | 書けるが API が変わり、バージョンで壊れた（#7729、#7532） | 最初から組み込み（保守者の主張） | 設定の場所がプロファイルと CMake の 2 か所 | machine file で宣言的 | 書けるが最難関 |
| コード生成 | Lua のスクリプトで強い | 不明（証拠なし） | 対象外（ビルドは CMake 側） | `custom_target` に摩擦 | genrule か Starlark |
| フラグの扱い | 確かめて間引く、重複を除く | 不明 | 対象外 | ターゲット単位 | `copts` |
| 規模 | 構成の時間（修正済み） | 証拠なし | ベンダーの主張では大規模 | 証拠なし | 強みだが人の費用が大きい |
| 文書 | 意味論が欠ける | 量は十分、難解 | 量は十分、道が複数 | 評判は良い（SciPy） | バージョンごとの差 |
