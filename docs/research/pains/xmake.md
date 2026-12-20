# xmake の不満と問題

- 調査日: 2026-12-20。issue の状態は、この日に `gh issue view` で確かめた。
- 調査バージョン: xmake v3.1.3（最新のリリース）。
- 手で確かめたもの: v3.1.3 を Windows 11 で動かし、MSVC（VS 2026、14.52）と clang-cl で、小さなプロジェクトのビルドを試した（下の「動かして確かめたこと」）。
- 証拠の書き方は [README.md](README.md#証拠の書き方) のとおり。
- 2023〜2024 年の不満は、下の「[2023〜2024 年の不満](#20232024-年の不満)」にある（2026-11 の調査）。ほかの節は、それが今も残るかと、その後に出た不満を記録する。

## 動かして確かめたこと

v3.1.3 で次を確かめた。

| 確かめたこと | 結果 |
|---|---|
| コンパイラの警告が見えるか | 見える。C4018・C4244 は `-v` なしで表示された。2023 年の「警告を隠す」は直っている（下の「出力」） |
| 何も変えずにもう一度ビルドしたとき、警告が見えるか | 見えない。最新だった手順の警告は再表示しない |
| コンパイラが受け付けないフラグ | `-Wbogus-flag-xyz` はコンパイラに試してから落とした。落としたことは `-v` を付けたときだけ表示され、既定では「add -v for getting more warnings ..」の 1 行だけ |
| GCC 形式のフラグを MSVC で使う | `-fno-math-errno` は、`-v -D` を付けても何も表示されずに消えた |
| どのファイルにも一致しない `add_files` | 警告「cannot match add_files(...)」を出し、ビルドは成功する |
| ヘッダの変更、`add_defines` の追加、MSVC から clang-cl への切り替え | どれも正しく再ビルドした |
| Visual Studio の更新 | 構成のたびに「Detecting Visual Studio environment (cached); run `xmake global --clean` first if vs updated」と表示する。VS の更新を自動では検出しないと読める（更新そのものは試していない） |
| Git Bash から実行 | プラットフォームが mingw になり、「cannot get program for cxx」で失敗した |

## 2023〜2024 年の不満

2026-11 の調査で集めたもの。今も残るかは、上の「動かして確かめたこと」と下の各節で確かめた。

**黙って違うことをする。** 最も詳しい批判は、2024-02-13 の David Chisnall によるものである。彼は xmake を CHERIoT RTOS（xmake の公式の利用者一覧に載っているプロジェクト）で使っている。指摘は具体的である。存在しないソースファイルは黙って飛ばされ、後でリンクエラーとして現れる。警告は `-w` を付けない限り隠れる。`add_cflags` はコンパイラごとの許可の一覧にあるフラグしか通さず、自作のツールチェーンからは一覧を広げられないため `{force = true}` が要る。`-Xclang` や `-mllvm` のように繰り返しが要るフラグは、黙って重複を除かれ、回避策は文書にない。コンパイラの更新がキャッシュの入力に入っておらず、`.xmake` を消す必要があった。ターゲットの種類は文字列で、打ち間違えると暗黙のルールが黙って外れる ([Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021))。UE4SS の貢献者も同じ方向の不満を書いた。再現性を「The biggest problem with xmake」と呼び、キャッシュのせいでクリーンや再クローンが要ること、失敗が成功に見えることがあることを挙げた ([RE-UE4SS Discussion #471](https://github.com/UE4SS-RE/RE-UE4SS/discussions/471))。

2026-12 の時点では、警告の非表示は直っていた。フラグの間引きと差分ビルドの誤りは、形を変えて残っている（下の各節）。

**逃げ道が見つけにくく、バージョンで変わる。** 複雑なことが「不可能」だった例は見つからなかった。代わりに、より新しい、またはより高度な API を保守者が issue で教える、という形が繰り返されている。`set_toolset("as","nasm")` では clang と gcc のツールチェーンが NASM に `-m64` を入れて失敗し、保守者は古いインターフェースだとして `add_toolchains("nasm")` を指示した ([#7729](https://github.com/xmake-io/xmake/issues/7729)、2026-12 も未解決)。STM32 向けの自作の `arm-none-eabi` ツールチェーンは 3.0.6 まで動き、3.0.7 で壊れた ([#7532](https://github.com/xmake-io/xmake/issues/7532))。`add_requires("libsdl 2.28", "libsdl_ttf")` は libsdl を 2 つのバージョンで入れてしまい、直すには `add_requireconfs("**.libsdl", ...)` が要る。4 年間 xmake を教えてきた SirLynix は、これを「requires advance knowledge of how xmake works」と評した ([#5745](https://github.com/xmake-io/xmake/issues/5745))。

**大規模での利用。** 「大規模なプロジェクトで使われていない」は否定される。Epic Games の Zen、Microsoft Research の CHERIoT RTOS、Cyber Engine Tweaks、LuisaCompute などが、自己申告の利用者一覧に載っている ([who is using xmake](https://xmake.io/about/who_is_using_xmake.html))。規模とビルドシステムの採用範囲は確かめていない。構成の時間には裏付けがあり、報告の後に直された。v3 では、自明なターゲット 1000 個の `xmake config` に 87.78 秒かかった（CMake 2.73 秒、Meson 3.89 秒、xmake 2.9.9 では 30.63 秒）。保守者は原因を「1000 targets × 100 rules = 100,000 jobs」と説明し、jobgraph は「not been stress-tested」だったと認めた ([#6775](https://github.com/xmake-io/xmake/issues/6775))。300 ターゲット・3000 ファイルを超える規模では、`--files=` による 1 ファイルのビルドが全ターゲットを走査して止まった ([#5860](https://github.com/xmake-io/xmake/issues/5860))。どちらも原因は、Lua をターゲットごと・ルールごとに評価する構成の経路にある。採用をためらう理由は、大規模な事例の不足と、作者がほぼ 1 人であることだった【逸話】([HN 46753037](https://news.ycombinator.com/item?id=46753037))。

**文書。** 不満は API の量ではなく、意味論が書かれていないことである。Chisnall の「The execution order is not actually documented anywhere」「their dependency model is totally undocumented」がそれにあたる ([Lobsters](https://lobste.rs/s/i2qnqj/why_cmake_sucks_2021))。加えて、Google の索引が弱いこと ([UE4SS #471](https://github.com/UE4SS-RE/RE-UE4SS/discussions/471))、`os.argv()` のような個別の欠落 ([#6919](https://github.com/xmake-io/xmake/issues/6919)) がある。2025 年の VitePress への移行では、API の索引のページが「inconvenient to maintain」として削除され、llms.txt に置き換えられた ([xmake-docs#227](https://github.com/xmake-io/xmake-docs/issues/227))。支援の知識の多くは中国語の issue にある。

**評価。** UE4SS の議論では xmake を推す声が 61% 対 38% で上回り、「If it works for you, it works on every other machine」と言われている ([UE4SS #471](https://github.com/UE4SS-RE/RE-UE4SS/discussions/471))。HN では、シェーダやアセットの処理が CMake より楽だという声がある【逸話】([HN 46753037](https://news.ycombinator.com/item?id=46753037))。再現性への評価は、利用者の間で割れている。

## 差分ビルドが、成功と報告して古いものを使う

2023 年の Chisnall の指摘（キャッシュの無効化を誤る、コンパイラの更新が入力に入っていない）は、形を変えて 2026 年も続いている。どれも、ビルドは成功と報告し、出来たものが古い。

- 前回のビルドと同じ秒に変えたソースが、再ビルドされない。「The build then links an object file that does not match the source, without any warning.」（[#7868](https://github.com/xmake-io/xmake/issues/7868)、2026-10、2026-11 に修正）
- 構成の変更でフラグが増えても、依存のターゲットが最新とみなされる。「downstream consumers silently link an artifact produced under the previous configuration」（[#7700](https://github.com/xmake-io/xmake/issues/7700)、2026-08、修正済み）
- 共有ライブラリの依存がリンクの入力に入っておらず、依存の公開シンボルが変わっても再リンクされない。ビルドは成功し、実行時に失敗する（[#7928](https://github.com/xmake-io/xmake/issues/7928)、2026-11、**未解決**）
- パッケージの `on_load` が設定を変えても、ビルドのハッシュが変わらない（[#7314](https://github.com/xmake-io/xmake/issues/7314)、2026-02、修正済み）

保守者は、内容のハッシュで判定する方法を「extremely I/O-intensive」として採らなかった（[#7918](https://github.com/xmake-io/xmake/issues/7918)、**未解決**）。判定は更新時刻が中心のまま残っている。

## 差分ビルドにならず、毎回すべてをビルドする

逆向きの誤りもある。こちらは遅いだけで、間違った結果にはならない。

- msvc-wine では毎回すべてをビルドする。保守者は環境がないとして、利用者に調べて PR を出すよう求めた（[#7891](https://github.com/xmake-io/xmake/issues/7891)、**未解決**）
- 1 つのファイルだけのモジュールを、毎回コンパイルし直す（[#7918](https://github.com/xmake-io/xmake/issues/7918)、**未解決**）
- PCH を使うと差分ビルドにならない（[#7261](https://github.com/xmake-io/xmake/issues/7261)、2026-02 に修正）
- アセンブリのファイルを毎回コンパイルする。原因はツールチェーンの壊れた依存ファイルで、保守者は性能を理由に回避しなかった（[#5327](https://github.com/xmake-io/xmake/issues/5327)、2024）
- 依存が変わっていない静的ライブラリを作り直す（[#7797](https://github.com/xmake-io/xmake/issues/7797)、2026-09 に修正）

## 書いたフラグが、黙って消える

xmake は、書かれたフラグをコンパイラが受け付けるかを確かめ、受け付けないと判断したものを落とす（`check.auto_ignore_flags`、既定で有効）。判断が誤ると、利用者のフラグが消える。落としたことは `-v` を付けないと見えない（上の「動かして確かめたこと」）。

- windows/arm64 で、リンカのフラグの確認がいつも失敗し、`/LTCG` などが黙って落ちる（[#7858](https://github.com/xmake-io/xmake/issues/7858)、2026-11 に修正）
- cl の警告 C5072 を、フラグを受け付けない印と誤る（[#7822](https://github.com/xmake-io/xmake/issues/7822)、**未解決**）
- 逆に、GCC が受け付けないフラグを通してしまう。保守者は、警告だけを出すフラグは「很难全部检测出来」（すべて検出するのは難しい）と答えた（[#6549](https://github.com/xmake-io/xmake/issues/6549)、2025）
- 自作のツールチェーンで足したフラグが、最初のビルドの後に消える（[#6404](https://github.com/xmake-io/xmake/issues/6404)、2025-05 から**未解決**）
- clang のツールチェーンが、NASM に受け付けない `-m64` を足す（[#7729](https://github.com/xmake-io/xmake/issues/7729)、**未解決**）

## 出力が切り詰められる、隠れる

- 「xmake silently hides compiler warnings」は 2024-01 に、警告を既定で表示する変更で直った（[#4473](https://github.com/xmake-io/xmake/issues/4473)）。上の確認と一致する。
- MSVC の警告の出力は、`-v -w` を付けても切り詰められる。保守者は「主要是为了避免刷屏」（画面を埋めないため）と答え、意図した動きとした。全部を見るには `-D` が要る（[#7212](https://github.com/xmake-io/xmake/issues/7212)、2026-01）
- エラーのログに出るファイルのパスが途中で切れ、場所が分からない（[#5214](https://github.com/xmake-io/xmake/issues/5214)、2024 に修正）
- 失敗したコマンドは、既定では表示されない。`-v` か `-vD` が要る【逸話】（[lidanger のブログ](https://www.listera.top/xmake-ce-shi/)。日付は未確認）

## Windows で、Visual Studio と MSVC の見つけ方が壊れる

xmake は `vcvarsall.bat` を実行して MSVC の環境を得る。その周りの不具合が、2026 年も開いている。

- 環境変数のどれかの値が長いと、VS の検出が失敗するか誤る。保守者は `vcvarsall.bat` に頼らない書き直しを考えている（[#7281](https://github.com/xmake-io/xmake/issues/7281)、**未解決**）
- VS が既定とする MSVC のバージョンを無視し、別のバージョンを選ぶ（[#7720](https://github.com/xmake-io/xmake/issues/7720)、**未解決**）
- Visual Studio 2026 のインストール先を誤る（[#7612](https://github.com/xmake-io/xmake/issues/7612)、**未解決**）
- オフラインで入れた MSVC を見つけられない（[#6797](https://github.com/xmake-io/xmake/issues/6797)、**未解決**）
- 上の確認のとおり、VS の環境はキャッシュされ、VS を更新したら利用者が `xmake global --clean` を実行する必要がある。

## エディタとの連携

- Windows で MSVC のプロジェクトから、clang 系のツールが読める compile_commands.json を作れない（[#4559](https://github.com/xmake-io/xmake/issues/4559)、2024-01 から**未解決**）
- clangd が `-imsvc` を知らないと失敗する（[#6058](https://github.com/xmake-io/xmake/issues/6058)、2025 に修正）
- 長いコマンドを `@` のファイルに書き出し、clangd が読めない（[#4734](https://github.com/xmake-io/xmake/issues/4734)、2024 に修正）
- 1 つのターゲットだけの compile_commands.json を作れない（[#7191](https://github.com/xmake-io/xmake/issues/7191)、**未解決**）
- Visual Studio のプロジェクトの生成が遅い。5 万ファイルで数時間かかった（[#5573](https://github.com/xmake-io/xmake/issues/5573)、**未解決**）
- Zed の拡張は、作者が「not working as expected」として保守をやめ、カタログから外された（[zed-industries/extensions#8260](https://github.com/zed-industries/extensions/pull/8260)、2026-11）

## 依存とパッケージ

- 依存が推移的でない。`add_requires("libsdl 2.28", "libsdl_ttf")` は SDL を 2 つのバージョンで入れる。直す設定は明示したときだけ効き、保守者は「I personally do not recommend using it」と書いた（[#5745](https://github.com/xmake-io/xmake/issues/5745)、2024）
- vcpkg のパッケージを 1 つずつ入れるため、vcpkg のバージョンの解決が壊れる。保守者は「Cascading dependencies from third-party package managers are not supported」と答えた（[#4366](https://github.com/xmake-io/xmake/issues/4366)、**未解決**）
- `.xmake` のキャッシュに古いバージョンが残る。保守者は `.xmake` を「内部文件，不对用户开放」（利用者に開いていない内部のファイル）とし、`xmake f -c` で直すよう答えた（[discussion #4471](https://github.com/xmake-io/xmake/discussions/4471)、2023）
- 2 つの依存が同じパッケージの別のバージョンを引くとリンクに失敗する、ABI が合わないとビルド済みのものがなくソースからビルドする、私的なネットワークでも GitHub に接続する【逸話】（[star-hengxing の FAQ](https://star-hengxing.github.io/p/xmake-%E5%B8%B8%E8%A7%81%E9%97%AE%E9%A2%98%E8%A7%A3%E7%AD%94/)、2023）

## 構成が、黙って既定に戻る

- `xmake f` に 1 つの設定だけを渡すと、ほかの設定が既定に戻る（debug が release に戻る、など）。本体は差分の構成に対応していない【逸話】（[star-hengxing の FAQ](https://star-hengxing.github.io/p/xmake-%E5%B8%B8%E8%A7%81%E9%97%AE%E9%A2%98%E8%A7%A3%E7%AD%94/)、2023。今も残るかは未確認）
- `xmake f` の既定は release で、後から `xmake.lua` に書いた debug の設定は `xmake f -c -m debug` まで効かない（CSDN の記事、2025。記事は取得できず、検索結果の抜粋だけ。未確認）

## 構成と起動の遅さ

- 何も変えていないビルドに約 11 秒かかった。原因は約 850 回の `g++ --version`（[#6767](https://github.com/xmake-io/xmake/issues/6767)、2025-09 に修正）
- 1,000 ターゲットの構成が遅い（[#6775](https://github.com/xmake-io/xmake/issues/6775)、2025-10 に改善。経緯は「[2023〜2024 年の不満](#20232024-年の不満)」）
- `includes("**/xmake.lua")` で止まる（[#5052](https://github.com/xmake-io/xmake/issues/5052)、2024 に修正）

## C++20 モジュール

対応を早くから掲げているが、不具合が多く開いている。

- モジュールを含むコンパイルで資源を大量に使い、弱いマシンで止まる（[#7933](https://github.com/xmake-io/xmake/issues/7933)、2026-12、**未解決**）
- モジュールのインターフェースを 2 つ定義しても、黙って成功する（[#4770](https://github.com/xmake-io/xmake/issues/4770)、2024 から**未解決**）
- モジュールを使うと ABI が合わずにシステムのライブラリとリンクできない（[#3855](https://github.com/xmake-io/xmake/issues/3855)、**未解決**）
- モジュールを使うプロジェクトから正しい CMakeLists.txt を作れない（[#3642](https://github.com/xmake-io/xmake/issues/3642)、**未解決**）

## CMake に移る理由

2026 年に、xmake から CMake に移ったプロジェクトがある。

- GrnGame は「We are phasing out XMake in favor of CMake.」とし、理由を「CMake has better tooling, more reproducible builds, and integrates libraries more easily.」と書いた（[GrnGame#13](https://github.com/GrnGame/GrnGame/pull/13)、2026-10）
- EirinMath は xmake を外して CMake に移り、利点として、利用する側が `find_package(EirinMath CONFIG)` で使えることを挙げた（[EirinMath#32](https://github.com/Koishi-Satori/EirinMath/pull/32)、2026-11）

下流の利用者が CMake から使えないことと、エディタやツールとの連携が CMake ほど揃っていないことが、離れる理由になっている。

## 文書と知識

- 文書が薄く、使える機能を issue・discussion・ソースから探す必要がある、AI が存在しない構文を書く（知乎の回答。ページは 403 で取得できず、検索結果の抜粋だけ。未確認）
- 2024 年以前の不満（意味論が書かれていない、検索しにくい）は「[2023〜2024 年の不満](#20232024-年の不満)」にある。

## 評価されている点

競合するなら、次に並ぶ必要がある。

- 使い始めやすく、そのまま動く。「extremely easy to use (while still being powerful) and really just works」【逸話】（[HN](https://news.ycombinator.com/item?id=30696061)、2022）
- Windows で開発しやすく、CI も組みやすい。xrepo が扱いにくい依存を用意する【逸話】（[TeXmacs の開発者の投稿](https://lists.nongnu.org/archive/html/texmacs-dev/2023-04/msg00005.html)、2023）
- Cargo に近い。「similar to Cargo in C/C++ ecosystem」【逸話】（[Lemmy](https://lemmy.world/post/3882557)）
- 保守者の対応が速い。上の issue でも、保守者が自ら直したものが多い（#7797、#7868、#6775）
- パッケージが 2045 ある（[packages.xmake.io](https://packages.xmake.io/)、2026-12-20）。C++20 モジュールとクロスコンパイルに対応する

## まとめ

| テーマ | 痛みの種類 | 根拠の強さ | 今も残るか |
|---|---|---|---|
| 差分ビルドが古いものを使う | 黙って間違える | 強い（2026 年の issue 4 件） | 一部（#7928 が未解決） |
| 毎回すべてをビルドする | 遅い | 強い | 一部（#7891・#7918 が未解決） |
| フラグが黙って消える | 黙って間違える | 強い（issue と手元の確認） | 残る（手元で確認、#7822・#6404 が未解決） |
| 出力の切り詰め・隠れたコマンド | 手間 | 中 | 切り詰めは意図した動き。警告の非表示は直った |
| VS と MSVC の見つけ方 | 手間・黙って間違える（別のバージョンを選ぶ） | 強い | 残る（4 件が未解決） |
| エディタとの連携 | 手間 | 中 | 一部（#4559 が 2 年未解決） |
| 依存が推移的でない、衝突が分かりにくい | 黙って間違える | 中 | 既定では残る（#5745） |
| 構成が既定に戻る | 黙って間違える | 弱い（逸話） | 未確認 |
| 構成と起動の遅さ | 遅い | 中 | 主なものは直った |
| C++20 モジュール | 黙って間違える・遅い | 中 | 残る |
| 下流が CMake から使えない | 手間 | 中（2026 年の移行 2 件） | 残る |
| 文書 | 学ぶことが多い | 弱い | 未確認 |
