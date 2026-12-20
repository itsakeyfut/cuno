# cabin の不満と問題

- 調査日: 2026-12-20。
- 調査バージョン: cabin `1efc8f49d0cb`（main、2026-12-20）。最新のリリースは 0.18.0（2026-11-02）で、main にはその後の未リリースの機能（共有ライブラリ・プラグイン・C++ モジュール、いずれも 2026-12-02〜03）が入っている。ports は [cabin-ports/ports](https://github.com/cabin-ports/ports) `37c4138b879c`（2026-12-20、1,186 パッケージ・1,280 バージョン）。以下の cabin のドキュメントへのリンクはこのバージョンのもの。cabin を動かしてはいない。
- 設計そのものの分析は、下の「[cabin の設計](#cabin-の設計)」にある（2026-11-27 のバージョンで調べたもの）。
- 証拠の書き方は [README.md](README.md#証拠の書き方) のとおり。各テーマに、利用者の不満か、公式に書かれた制約かを付ける。

利用者は少ない。Hacker News の投稿は 2 件で、どちらもコメントは 0 件だった（[2022-06 の Poac](https://news.ycombinator.com/item?id=31793352)、[2025-12 の Cabin](https://news.ycombinator.com/item?id=46314315)）。r/cpp、Zenn、Qiita で Poac・cabin を扱った議論は、検索では見つからなかった（X は検索していない）。そのため、利用者の声は cabin の issue と Discussions がほぼすべてで、多くのテーマは cabin 自身が書いた制約による。

## 公開の依存を誰も取れない、Git の依存もない

**種類: 公式の制約（利用者の要望あり）**

依存の書き方は、バージョンの要求・パス・ワークスペースの 3 つだけである（[dependency-kinds.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/dependency-kinds.md)）。バージョンの要求は既定でホストするレジストリから解決するが、そのレジストリは「restricted to its maintainer」で、「no other account can sign in to it or read from it yet, and anonymous requests are refused」（[remote-registry.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/remote-registry.md)）。foundation ports も同じで、「hosted foundation ports are not available to the public yet」とある（[foundation-ports.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/foundation-ports.md)）。つまり今、保守者以外が `cabin-ports/zlib` を依存に書くと、解決は拒まれる。残る道は、ports のレシピを手元に置いてローカルのファイルのレジストリ（`--index-path`）を作るか、パスで依存することである。

Git は、取得の手段としても（「Git / OCI / GHCR transports」を持たない、[artifacts.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/artifacts.md)）、インデックスとしても（「Git repository indexes」は対象外、[registry-design.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/registry-design.md)）扱わない。利用者は 2023 年に Git の依存を求め（[Discussion #757](https://github.com/orgs/cabinpkg/discussions/757)）、C++ 実装の Poac では一度入った（同 Discussion の保守者の返信が [PR #799](https://github.com/poac-dev/poac/pull/799) を指す）。2025 年にも raylib を `git = ...` で足そうとした利用者がいる（[Discussion #1071](https://github.com/orgs/cabinpkg/discussions/1071)）。2026-05 の Rust への書き直し（[#1271](https://github.com/cabinpkg/cabin/issues/1271)）の後の依存の書き方に Git はない。conan のインデックスを使いたいという要望もある（[Discussion #1208](https://github.com/orgs/cabinpkg/discussions/1208)、返信なし）。

調査バージョンでも成り立つ。レジストリをいつ公開するかは、読んだ文書には書かれていない（未確認）。

## 既存のライブラリは書き直した port だけで、上流と同じものにならない

**種類: 公式の制約**

cabin は既存のライブラリを、上流のビルドを呼ばずにソースの一覧へ書き直す（下の「[cabin の設計](#cabin-の設計)」）。そのうえで、レジストリから来る依存の生のフラグは捨てる。`link-libs` は「kept even for untrusted (registry) dependencies, unlike the raw `cflags` / `cxxflags` / `ldflags` arrays which are dropped」（[profiles.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/profiles.md)）。結果として、上流が付けるフラグを port が再現できない。ports のうち 40 パッケージの `cabin.toml` が、「Cabin drops a dependency's raw compiler flags」を理由に上流のフラグを再現しないと書いている（ports を `raw compiler flags` で検索して数えた）。

- freetype は「-fvisibility=hidden is not reproduced (Cabin drops a dependency's raw compiler flags)」と書き、これをリンクした共有オブジェクトが FreeType の内部のシンボルも公開してしまうと述べる（[freetype/2.15.0/cabin.toml](https://github.com/cabin-ports/ports/blob/37c4138b879c/ports/fr/freetype/2.15.0/cabin.toml)）。box2d・box3d も同じく、上流の隠したシンボルの可視性を再現しないと書く。
- 位置独立コード（`-fPIC` 相当）を再現しないと書く port もある（ports のコメント）。
- 共有か静的かを選ぶ手段はない。「nothing in the port vocabulary selects a shared or static build」（[foundation-ports.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/foundation-ports.md)）。
- port の追加は「Not a submission queue.  New foundation ports require a curated review.」で、ports リポジトリは issue を閉じている（`gh` で確認）。利用者が自分で足す道はない。
- ゲームとメディアでよく使うライブラリの port がない。SDL・SDL2・SDL3・FFmpeg・raylib・GLFW・Dear ImGui・Qt・bgfx・OpenAL Soft は ports に見つからなかった（ディレクトリ名で探した）。

これは「黙って間違える」種類の痛みである。ビルドは成功し、出来たライブラリだけが上流のビルドと違う。違いは各 port のコメントには書いてあるが、利用者がビルドの時に知らされるかは未確認。

調査バージョンでも成り立つ。

## Windows とツールチェーンの幅が狭い

**種類: 利用者の不満（過去）と公式の制約（現在）**

Windows で使えるかという質問は 2023・2025・2026 年に繰り返されている（[Discussion #780](https://github.com/orgs/cabinpkg/discussions/780)、[#1218](https://github.com/orgs/cabinpkg/discussions/1218)、[#1264](https://github.com/orgs/cabinpkg/discussions/1264)）。保守者は 2026-06-05 に「Windows/MSVC support will be shipped in the next release」と答えた。Windows と MSVC の変更がリリースノートに現れるのは 0.18.0（2026-11-02）である。それが最初の Windows 対応のリリースかは未確認。

今の制約は次のとおり（[installation.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/installation.md)、[toolchains.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/toolchains.md)「Known limitations」、[targets.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/targets.md)）。

- Windows の既定は MSVC。GCC/Clang 系は「best-effort」で、CI が試すのは `--target x86_64-w64-mingw32` の MinGW-w64 GCC だけ。MinGW を対象にした Clang は試していない。clang-cl の扱いは読んだ範囲では書かれていない（未確認）。
- `.bat` / `.cmd` のツールは拒む（`zig-cc.cmd` のような shim が使えない）。
- MSVC のビルドでは `pkg-config` を使えない。
- C++ モジュールは MSVC・clang-cl・Apple Clang では「Refused」。Windows ではどのツールチェーンも試していない。ヘッダユニットと `import std;` は作らない（main のみ、未リリース）。
- Windows の C ランタイムは、共有ライブラリかプラグインを含むビルドでは `/MD`、それ以外はコンパイラの既定。ビルドスクリプトが渡すライブラリのランタイムは「does not check」。

調査バージョンでも成り立つ。

## コンパイラとリンカのフラグの逃げ道が狭い

**種類: 利用者の不満と公式の制約**

- 静的リンクの実行ファイルを作りたいという質問に、保守者は「There is currently no first-class support for `--static`」と答え、プロファイルの `ldflags` を回避策に示した（[#1400](https://github.com/cabinpkg/cabin/issues/1400)、2026-06）。
- macOS で `ldflags = ["-framework", "Metal"]` が、`-` で始まる、または不正な文字を含むとして拒まれた。保守者は「restrictive to avoid any vulnerabilities」と答え、後に直した（[Discussion #1170](https://github.com/orgs/cabinpkg/discussions/1170)、2025-07 に修正）。
- `-fmodules-ts` のようなフラグを渡す方法がドキュメントに見つからないという質問は返信がない（[Discussion #1217](https://github.com/orgs/cabinpkg/discussions/1217)、2025-09、C++ 実装の時代）。今はプロファイルの `cflags` / `cxxflags` がある（[profiles.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/profiles.md)）。
- 先送りされているもの: 生のフラグを渡す CLI の逃げ道（`--cflag`）、`LD` によるリンカの選択、パッケージごとの `[toolchain]` の上書き、マニフェストが宣言するプローブ（生成する設定ヘッダの裏の検査）（[toolchains.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/toolchains.md)「Deferred / out of scope」）。
- `/std:c++latest` は「intentionally **not** mapped」で、環境変数 `CXXFLAGS` から入れるしかない。その道は「deliberately unvalidated and unpinned」（[language-standards.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/language-standards.md)）。

前の 2 件は直ったか回避策がある。先送りの項目は調査バージョンでも成り立つ。

## ビルドスクリプトは閉じ込められる環境でしか動かない

**種類: 公式の制約**

ビルドスクリプトは「confined, and only confined」で、閉じ込められない環境ではビルドが止まる（[build-scripts.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/build-scripts.md)「Confinement」）。スクリプトを持つ port（openssl など）に依存すると、次の条件がそのまま利用者に来る。

- Linux は Landlock を有効にした 6.2 以上が要る。他の OS では「a package with a build script does not build」。Landlock を切ったコンテナや古いカーネルの CI で止まるかは未確認。
- Windows では SDK のディレクトリを開くために ACL を書き換えるので、中身が多いほど遅い。`Program Files` の下のように ACL を変えられない場所は「fails the build: copy the SDK to a directory of yours」。FAT32・exFAT の上ではビルドが止まる。
- Windows では、スクリプトが `_spawn` で起こしたプログラム（MSVC のコンパイラを含む）が `0xC0000005` や `0xC0000409` で落ちることがある、と cabin 自身が書いている。
- 一方、依存のスクリプトは許可なしに走る（「runs the first time you build what depends on it, without asking」）。閉じ込めの外に漏れるもの（Linux で任意のパスの有無や全プロセスのコマンドライン、macOS で多くのパスの読み取り）も同じページに並ぶ。

調査バージョンでも成り立つ。

## 書くことと覚えることが多い

**種類: 公式の制約（利用者の声は弱い）**

マニフェストに言語のバージョンの既定値はなく、「every target that compiles C++ sources needs an effective value」（[manifest.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/manifest.md)）。`cabin new` は C++17 を書き込むので最初は困らないが（[new-and-init.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/new-and-init.md)）、ヘッダだけのターゲットは利用者向けのバージョンも宣言しないと読み込みで拒まれる（[language-standards.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/language-standards.md)）。名前、パッチ、アーカイブの規則は細かく、拒む条件が多い（例: パッチは `-p1` 固定・fuzz なし・`git format-patch` の出力は拒否、[manifest.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/manifest.md)）。

利用者の声としては、2023 年に「the current documentation is brief on how poac works」と、何ができて何ができないかの説明を求めた投稿がある（[Discussion #768](https://github.com/orgs/cabinpkg/discussions/768)）。保守者は 2026-06 に「These are now well documented」と返した。今の文書は 36 ファイルあり、分量は足りている。分量が多すぎて学ぶのが重いという利用者の不満は見つからなかった。このテーマは文書から読み取った推論で、根拠は弱い。

## 一人の保守者、外からの貢献を受けない、変化が速い

**種類: 公式の制約と利用者の不安**

- 「Cabin currently does not accept external pull requests」で、開発は「maintainer-only」（[CONTRIBUTING.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/CONTRIBUTING.md)）。モジュール対応を手伝いたいという申し出も同じ理由で断られた（[#1505](https://github.com/cabinpkg/cabin/issues/1505)）。
- 保守者は時間の不足を繰り返し書いている。「The biggest problem is that I simply don't have enough time」（[Discussion #1033](https://github.com/orgs/cabinpkg/discussions/1033)、2024-11）、「I don't have enough time to work on this project these days」（[Discussion #1140](https://github.com/orgs/cabinpkg/discussions/1140)、2025-02）。
- winget・Scoop・deb・rpm での配布は「to reduce my workload」で行わない（[#1858](https://github.com/cabinpkg/cabin/issues/1858)）。入れ方は cargo-binstall などに限られ、Ninja（1.10 以上、モジュールには 1.11 以上）も別に入れる（[installation.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/installation.md)）。
- 2026-05 に実装全体を Rust で書き直した。PR は「This is bootstrapped with AI」と書く（[#1271](https://github.com/cabinpkg/cabin/issues/1271)）。利用者の 1 人は、C++ の依存管理を謳うツールが自身の開発で Cargo に頼ることに「raises question about the legitimacy of cabin pkg」と書いた【逸話】（[Discussion #1140](https://github.com/orgs/cabinpkg/discussions/1140)）。
- 「Cabin is still pre-1.0.  Some features may be incomplete, experimental, or subject to redesign.」（README）。ビルドの実行は GNU Make から Ninja に移り、保守者は 2025-02 に自前のバックエンドを作る、Ninja の予定はないと書いた後、Ninja を採った（同 Discussion）。設計が短い期間で変わる。

調査バージョンでも成り立つ。

## C++ 実装の時代の、ビルドの正しさの問題

**種類: 利用者の不満（過去）**

- ヘッダを変えても作り直さず、古いヘッダのままビルドされる（[#778](https://github.com/cabinpkg/cabin/issues/778)、2023-05、2023-12 に閉じた）。
- `poac run` を 2 度続けると、2 度目に依存が見つからないと失敗する（[#790](https://github.com/cabinpkg/cabin/issues/790)、2023-07）。
- cabin 自身を `cabin build` でビルドできない（[#1172](https://github.com/cabinpkg/cabin/issues/1172)、2025-05）。

どれも Rust への書き直しより前の C++ 実装のもので、閉じている。今はビルドの実行と依存の追跡を Ninja に任せている（下の「[cabin の設計](#cabin-の設計)」）。今のバージョンで同じ種類の問題が起きないかは未確認。

## cabin の設計

2026-11-27 のバージョン（cabin `3a2b2fe59193`、ports `5c3d60f7a076`）のドキュメントとコードで調べたもの。cabin を動かしてはいない。上の各節は 2026-12-20 のバージョンで確かめ直している。この節のうち、その後に変わったことが分かっているものは、節の終わりに書く。

### どういう競合か

| 項目 | 内容 |
|---|---|
| 始まり | 2018 年。2018 年度の未踏 IT 人材発掘・育成事業で始まった（README） |
| 実装 | Rust |
| 規模 | ★1,521、貢献者 30 人、最新は 0.18.0（2026-11-02）。0.14〜0.18 を 2026 年に出している |
| ライセンス | Apache-2.0（本体、ports とも） |
| 状態 | 1.0 前。ホストするレジストリ（`registry.cabinpkg.com`）は限定公開のアルファで、匿名の要求は拒む（[remote-registry.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/remote-registry.md)） |

自らを「an opinionated build and package manager for conventional C/C++ projects」と呼び、「best suited for projects that want a simple, explicit, package-oriented workflow rather than a fully programmable build system」と書く（README）。位置づけは「*Cargo-inspired*, not *Cargo-compatible*」で、比べる相手は Cargo だけである（[index.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/index.md)）。CMake・vcpkg・Conan に対する位置づけは書いていない（vcpkg と Conan とは連携しない、とだけある。[system-dependencies.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/system-dependencies.md)）。

cuno との重なりは大きい。TOML のマニフェスト、`new`・`init`・`build`・`run`・`test`・`fmt`・clang-tidy、ロックファイル、パスの依存、features、ワークスペース、プロファイル。同じ利用者を取り合う、正面からの競合である。

### 何を目指すか

cabin が解決しようとしているのは、C/C++ のプロジェクトを、宣言で整った、再現性の高いパッケージとして扱えるようにすることである。そのために、次の選択を一貫して取っている。

- **すべてを明示させる。** ターゲットごとに `type`・`sources`・`include-dirs`・`deps` を書く。言語のバージョンにも既定値がなく、「There is no built-in default」（[manifest.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/manifest.md)）。
- **既存のライブラリは、宣言に書き直す。** 「foundation ports」は、`cabin.toml` を持たない既存のライブラリを cabin のパッケージに作り直したもの（[foundation-ports.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/foundation-ports.md)）。上流の tarball を URL と SHA-256 で固定し、ソースの一覧を `cabin.toml` に書き直す。CMake などの上流のビルドは呼ばない。
- **公開物は、検証したものと同じ手順で組み立てる。** port の取り込みは「Every step is declarative: no commands run」で、レジストリの検証も同じ宣言の手順を再生する（[manifest.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/manifest.md)）。
- **ビルドの実行は Ninja に任せる。** `build.ninja` と `compile_commands.json` を作り、Ninja（1.10 以上）を呼ぶ（[installation.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/installation.md)、`crates/cabin-ninja`）。
- **外のコードは、OS の機能で閉じ込めて動かす。** ビルドスクリプトは「confined, and only confined」で、閉じ込められない環境ではビルドを止める（[build-scripts.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/build-scripts.md)）。

### 良いところ

**安全性の作り込み。** ビルドスクリプト（パッケージの直下の `build.c` / `build.cpp`）の閉じ込めは、3 つの OS それぞれで作り込まれている（`crates/cabin-sandbox`）。

- 共通: 環境変数を消してから、必要なものだけ渡す。書き込めるのは、実行ごとに作り直す出力・結果・HOME・一時ディレクトリだけ。ネットワークなし。終わったら子孫のプロセスをすべて止める。閉じ込められなければ「never starts the program unconfined」。
- Linux: Landlock（ABI 3、Linux 6.2 以上が必須）と、手書きの seccomp。
- macOS: `sandbox-exec` のプロファイル。
- Windows: 能力を持たない AppContainer をジョブオブジェクトに入れる。書き込みの許可は、コンテナの SID への一時的な ACE で与える。
- 自ら書いた限界も具体的である（上の「ビルドスクリプトは閉じ込められる環境でしか動かない」）。

一方で、依存のビルドスクリプトは許可なしに走る。「registry package's script runs the first time you build what depends on it, without asking」とあり、利用者には「Read a build script before you build a package you do not trust」と勧める（[build-scripts.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/build-scripts.md)）。スクリプトを再び走らせるかは、cabin のバージョン、ツールチェーン、環境変数、スクリプトとツールのハッシュなどを入れた SHA-256 のキーで決める。`rerun-if-changed` があればその内容で、なければパッケージのファイルの大きさと時刻で判定する。

**宣言に書き直す道の作り込み。** 上流の固定（URL・SHA-256・展開のときに落とす先頭のディレクトリ）、上流にある生成済みのファイルのコピー（libpng の `pnglibconf.h.prebuilt`）、ずれを許さないパッチ（`-p1` 固定、fuzz なし）、`cfg(...)` によるプラットフォームごとのソースの切り替え（freetype）。生成が要るヘッダ（`config.h`）は、上流の生成済みのファイルのコピーか、パッチで足すかで済ませ、ビルドスクリプトは最後の手段にしている（ビルドスクリプトを持つ port は openssl・boost-python・boost-mpi の 3 つ）。

**パッケージの仕組み。** 名前は必ず `<scope>/<name>` で、scope は GitHub のログイン名（[package-index.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/package-index.md)）。インデックスはパッケージごとの JSON で、ローカル（`--index-path`）か、疎な HTTP（`--index-url`）。バージョンの解決は PubGrub で、グラフ全体で 1 つの名前に 1 つのバージョン。features は Cargo と同じく足し合わせる方式（「public, additive, named-boolean capabilities」、`dep:x`、`x/feat`。[features.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/features.md)）。`cabin vendor` は、ロックファイルで固定したバージョンを `vendor/` にファイルのレジストリとして置き、`--offline --index-path ./vendor` で使う。

**ツールチェーンの細部。** MSVC は `find_msvc_tools` クレートで、レジストリと COM から見つける。vcvars も vswhere も走らせない（`crates/cabin-toolchain/src/msvc.rs`）。`VSLANG=1033` で `/showIncludes` の出力を英語に固定し、Ninja の `deps = msvc` で読む。MSVC のデバッグ情報は、並列のコンパイルが 1 つの PDB を取り合わないよう `/Z7` にする（`crates/cabin-driver/src/lower.rs`）。

**ワークスペースとコマンド。** ワークスペースの継承は、項目ごとに `{ workspace = true }` と書いたものだけ（「a member that does not opt in inherits nothing」。[workspaces.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/workspaces.md)）。上の階層で見つけたルートは、持ち主が同じで、リンクでなく、誰でも書けるものでないときだけ信用する。`cabin test` の `--junit`・`--test-timeout`・`--test-jobs`（[testing.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/testing.md)）、`explain`、`metadata`、`tree`、`install`、補完と man ページの生成（`compgen` / `mangen`）。

### その後に変わったこと

- ports は 2026-11-27 には 932 のバージョンがあった。2026-12-20 には `cabin-ports/ports` に移り、1,186 パッケージ・1,280 バージョンある（上の「既存のライブラリは書き直した port だけで、上流と同じものにならない」）。
- ライブラリの種類は、2026-11-27 のバージョンでは静的とヘッダだけだった（[targets.md](https://github.com/cabinpkg/cabin/blob/3a2b2fe59193/docs/targets.md)）。2026-12-02〜03 に、共有ライブラリ・プラグイン・C++ モジュールが main に入った（まだリリースされていない）。

## 評価されている点

- 「CMake is absolutely terrible. Cargo is amazing. Cabin is amazing.」（[Discussion #1140](https://github.com/orgs/cabinpkg/discussions/1140)）。
- Windows 対応を待つ利用者は「cabin was and IS great thing」と書き、比べて xmake は「kinda tricky to use lua as configuration file」と述べた（[Discussion #1264](https://github.com/orgs/cabinpkg/discussions/1264)）【逸話】。
- モジュール対応を求めた利用者は「in comparison to other build systems I really like it」（[#1505](https://github.com/cabinpkg/cabin/issues/1505)）【逸話】。
- 要望への反応は速いことがある。`-framework` の拒否は 2 か月で直り（Discussion #1170）、テストを個別に走らせる機能（Discussion #1249）、出力先の変更（`--build-dir`、Discussion #1265）、静的ライブラリ、依存のビルド（Discussion #1033）が入った。
- 文書は自らの限界を具体的に書く。閉じ込めの漏れ（build-scripts.md）、Windows の既知の限界（toolchains.md）、port ごとに再現しないフラグ（ports のコメント）。利用者が「何ができないか」を事前に知れる。
- `cabin test` は、テストの対象がないときに CI が黙って通らないようエラーにする（[testing.md](https://github.com/cabinpkg/cabin/blob/1efc8f49d0cb/docs/testing.md)）。

## まとめ

| テーマ | 種類 | 痛みの種類 | 根拠の強さ |
|---|---|---|---|
| 公開の依存を誰も取れない、Git の依存もない | 公式の制約（要望あり） | 書けない | 強い（公式文書、Discussion #757・#1071） |
| port は上流と同じものにならない、ゲーム系の port がない | 公式の制約 | 黙って間違える / 書けない | 強い（profiles.md、40 の port のコメント） |
| Windows とツールチェーンの幅が狭い | 利用者の不満（過去）・公式の制約 | 書けない | 強い（Discussion 3 件、toolchains.md） |
| フラグの逃げ道が狭い | 利用者の不満・公式の制約 | 手間 / 書けない | 中（#1400、Discussion #1170・#1217、先送りの一覧） |
| ビルドスクリプトは閉じ込められる環境でしか動かない | 公式の制約 | 書けない / 遅い | 中（公式文書のみ、利用者の報告なし） |
| 書くことと覚えることが多い | 公式の制約 | 学ぶことが多い / 手間 | 弱い（文書からの推論、Discussion #768 は解決済み） |
| 一人の保守者、貢献を受けない、変化が速い | 公式の制約・利用者の不安 | 手間 | 中（CONTRIBUTING.md、保守者の発言） |
| C++ 実装の時代のビルドの正しさ | 利用者の不満（過去） | 黙って間違える | 弱い（閉じた issue、今のバージョンでは未確認） |
