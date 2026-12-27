# ビルドと実行

このページでは、`cuno build`、`cuno run`、`cuno check`、`cuno clean` の使い分けと、最適化したビルドや複数の実行ファイルの扱い方を案内します。

## ビルドする

CMake では、まず構成してからビルドします。設定を変えたら構成し直し、ビルドの種類ごとにディレクトリを分けることもあります。

```sh
cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Debug
cmake --build build
```

cuno には構成の手順がなく、`cuno build` でビルドします。

```sh
cuno build
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.06s
```

- `Compiling` の行には、パッケージの名前とバージョン、使ったコンパイラとそのバージョンが出ます。依存があれば、依存ごとにも 1 行出ます（[コマンドの仕様](../specs/commands.md#cuno-build--cuno-check)）。
- 実際にどんなコマンドラインでコンパイラが呼ばれているか見たいときは、`-v` を付けます。コンパイルとリンクのたびに、実行するコマンドラインを `Running` の行に示します。`-q` では、エラーと警告とコンパイラの出力だけになります。
- 失敗すると、コンパイラの出力の後に `error: could not compile`（リンクなら `could not link`）が出て、終了コードは `1` です。
- 別のコンパイラを使うには、`cuno build --compiler clang` のように選びます。`Cuno.toml` はそのままで、同じ意味のフラグが Clang 向けに作られます（[コマンドの仕様](../specs/commands.md#ビルド系コマンドと-lintbuild--run--check--test--lintで使えるもの)、[ビルドの仕様](../specs/build.md#設定とフラグの対応)）。

## 変わったところだけビルドし直す

何もしなくても、2 回目からは変わったソースだけをコンパイルし、ソースは並列にコンパイルします。何も変わっていなければ、`Finished` の行だけが出ます（[ビルドの仕様](../specs/build.md#差分ビルド並列ビルド)）。

```text
    Finished `dev` profile [unoptimized + debuginfo] in 0.22s
```

- 読んでいるヘッダの変更も、コンパイラ自身が報告する依存から分かります。`Cuno.toml` の設定やコンパイラが変わって、コマンドラインが変わった場合もコンパイルし直します（[ビルドの仕様](../specs/build.md#変更の判定)）。
- 更新時刻だけでなく内容も比べるので、バックアップから古いファイルを戻した場合も見逃しません。
- コンパイルの途中に保存したファイルは、次のビルドでもう一度コンパイルされます。コンパイラが保存の前と後のどちらの内容を読んだか、時刻からは分からないためです。更新時刻の刻みが粗いファイルシステム（FAT など）にあるファイルや、cuno がコンパイルを始めた時刻をファイルシステムの時計で測れないときは、始める 2 秒前から後に保存したファイルも同じように扱います（同じ節）。
- 並列数を変えたいときは `-j` です。既定は CPU のコア数です（[コマンドの仕様](../specs/commands.md#ビルド系コマンドと-lintbuild--run--check--test--lintで使えるもの)）。

## 実行する

`cuno run` は、`cuno build` と同じようにビルドしてから実行します。ビルドしてから実行ファイルのパスを打ち込む必要はありません（[コマンドの仕様](../specs/commands.md#cuno-run)）。

```sh
cuno run
cuno run -- --width 1280   # -- の後ろはプログラムへの引数
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.03s
     Running `target\debug\app.exe`
```

- プログラムは、プロジェクトのルート（`Cuno.toml` のある場所）を作業ディレクトリにして動きます。ゲームのアセットを相対パスで読むときの基準です。
- `cuno run` の終了コードは、プログラムの終了コードです。
- プログラムがクラッシュしたときは、終了コードに名前を付けて示します（Linux と macOS ではシグナルの名前）。`0xC0000005` の意味を調べに行く必要はありません。

  ```text
  error: `target\debug\app.exe` ended with exit code 0xC0000005, access violation
  ```

## 最適化してビルドする

CMake なら `CMAKE_BUILD_TYPE=Release` で構成し直すか、マルチ構成のジェネレーターで `--config Release` を付けるところです。cuno では `--release` を付けると、`release` プロファイルでビルドします。付けなければ `dev` プロファイルです（[ビルドの仕様](../specs/build.md#プロファイル)）。

```sh
cuno build --release
cuno run --release
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `release` profile [optimized] in 1.03s
```

| | `dev` | `release` |
|---|---|---|
| 最適化（`opt-level`） | `0` | `3` |
| デバッグ情報（`debug-info`） | あり | なし |
| `assert`（`debug-assertions`） | 有効 | 無効（`NDEBUG` を定義） |
| リンク時最適化（`lto`） | なし | なし |

release でもデバッガで追えるようにする、リンク時最適化を効かせる、といった変更は、`Cuno.toml` の `[profile.dev]` と `[profile.release]` に書きます（[設定ファイルの仕様](../specs/manifest.md#profilename)）。

```toml
[profile.release]
debug-info = true   # release でもデバッガで追えるようにする
lto = true
```

`--release` は `cuno test` と `cuno check` にも使えます。

プロファイリング用のビルドがほしいときは、既存のプロファイルを受け継いで、独自のプロファイルを作れます。`--profile <名前>` で使い、出力は `target/<名前>/` に置きます（[ビルドの仕様](../specs/build.md#プロファイル)）。

```toml
[profile.profiling]
inherits = "release"   # release の設定を受け継ぐ
debug-info = true
```

## できたものの置き場所

ビルドしたものは `target/` に置かれます（[ビルドの仕様](../specs/build.md#出力先ディレクトリ)）。

```text
target/
├── debug/            # dev プロファイル
│   ├── app.exe
│   ├── obj/app/      # オブジェクトファイル
│   └── test/app/     # cuno test のビルド
└── release/          # release プロファイル
```

- 置き場所を変えたいときは、次のどれかで指定します。先にあるものが優先されます: `--target-dir`、環境変数 `CUNO_TARGET_DIR`、`.cuno/config.toml`、`Cuno.toml` の `[build] target-dir`、ユーザー単位の `config.toml`、既定の `target/`（同じ節）。
- `.gitignore` には、`cuno new` が `target/` を書いています（[コマンドの仕様](../specs/commands.md#生成するもの)）。

## 型と文法だけを確かめる

書いたコードがコンパイルを通るかだけを知りたいときは、`cuno check` です。リンクはせずに、コンパイルのエラーだけを確かめます。Clang 系ではオブジェクトも作らないので、`cuno build` より速く終わります（[コマンドの仕様](../specs/commands.md#cuno-build--cuno-check)）。

```sh
cuno check               # プログラムのソース
cuno check --tests       # テストのビルド
cuno check --all-targets # 両方
```

```text
    Checking app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 0.28s
```

MSVC と GCC では、`cuno check` はリンクしないだけで、ビルドと同じコンパイルをします。構文だけの確認（`/Zs`、`-fsyntax-only`）では出ない診断があり、`check` が通ってもビルドが失敗しうるためです。続く `cuno build` はリンクだけをします（同じ節）。

## 消す

出力先を消すには、`rm -rf build` のように手で消す代わりに `cuno clean` を使います。

```sh
cuno clean            # target/ をすべて消す
cuno clean --release  # target/release/ だけを消す
```

```text
     Removed 28 files
```

cuno は、自分で作った出力先と、空のまま使い始めた出力先にだけ印（`.cuno-target`）を置き、印のないディレクトリは消しません。`target-dir` を書き間違えても、ほかのディレクトリは消えません（[コマンドの仕様](../specs/commands.md#cuno-clean)）。

## 複数の実行ファイル

ゲーム本体とアセットを変換するツールのように、1 つのパッケージから複数の実行ファイルを作ることがあります。CMake では、共通部分をライブラリにまとめ、実行ファイルごとに `add_executable` を書いてリンクします。

```cmake
add_library(app_core STATIC src/calc.cpp)
add_executable(app src/main.cpp)
add_executable(tool src/bin/tool.cpp)
target_link_libraries(app PRIVATE app_core)
target_link_libraries(tool PRIVATE app_core)
```

cuno では、`src/bin/` の直下にソースを置くと、1 つずつ別の実行ファイルになります。名前はファイル名です（[設定ファイルの仕様](../specs/manifest.md#bin)）。

```text
src/
├── main.cpp       # 実行ファイル app（パッケージ名）
├── calc.cpp       # パッケージ本体。どの実行ファイルにもリンクされる
└── bin/
    └── tool.cpp   # 実行ファイル tool
```

- `src/main.cpp` と `src/bin/` 以外のソースはパッケージ本体で、すべての実行ファイルとテストにリンクされます（[プロジェクト構成の仕様](../specs/project-layout.md#エントリファイルとパッケージ本体)）。
- 実行ファイルが複数あるとき、`cuno run` で動かすものは `--bin` で選びます。選ばなければ、候補を示してエラーになります（終了コード 2）。

  ```text
  error: several executables can be run; choose one with --bin
  help: available: app, tool
  ```

- 名前や場所を自分で決めるには（たとえば Windows でコンソールの窓を出さずにゲームを起動するには）、`Cuno.toml` に `[[bin]]` を書きます。`[[bin]]` を 1 つでも書くと、`src/bin/` の自動検出は止まり、書いたものだけが実行ファイルになります（[設定ファイルの仕様](../specs/manifest.md#bin)）。

  ```toml
  [[bin]]
  name = "game"
  path = "src/main.cpp"
  subsystem = "windows"   # Windows でコンソールの窓を出さない
  ```

## 予定

- ビルドキャッシュ（sccache / ccache）: 使いません。時期は未定（[ロードマップ](../roadmap.md#将来の検討事項)）。プリコンパイルヘッダとユニティビルドは使えます（[ビルドの仕様](../specs/build.md#ビルド設定)）。
- `--target` によるクロスコンパイル: 予定（時期未定、#619）。いまは指定するとエラーになります。
