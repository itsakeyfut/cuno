# ビルドと実行

このページを読むと、`cuno build`、`cuno run`、`cuno check`、`cuno clean` を使い分け、最適化したビルドや複数の実行ファイルを扱えるようになります。

ここに書くことはどれも仕様（[commands.md](../specs/commands.md#cuno-build--cuno-check)、[build.md](../specs/build.md)、[project-layout.md](../specs/project-layout.md#エントリファイルとパッケージ本体)）にあることです。このページは新しいことを決めません。食い違えば仕様が正しいものです。出力の例は、Windows で MSVC を使ったときのものです。

## ビルドする

```sh
cuno build
```

```text
   Compiling app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 1.06s
```

- `Compiling` の行には、パッケージの名前と版、使ったコンパイラとその版が出ます。依存があれば、依存ごとにも 1 行出ます（[commands.md](../specs/commands.md#cuno-build--cuno-check)）。
- `-v` を付けると、コンパイルとリンクのたびに、実行するコマンドラインを `Running` の行に示します。`-q` では、エラーと警告とコンパイラの出力だけになります。
- 失敗すると、コンパイラの出力の後に `error: could not compile`（リンクなら `could not link`）が出て、終了コードは `1` です。

## 変わったところだけビルドし直す

2 回目からは、変わったソースだけをコンパイルし、ソースは並列にコンパイルします。何も変わっていなければ、`Finished` の行だけが出ます（[build.md](../specs/build.md#差分ビルド並列ビルド)）。

```text
    Finished `dev` profile [unoptimized + debuginfo] in 0.22s
```

- 読んでいるヘッダの変更も、コンパイラ自身が報告する依存から分かります。`Cuno.toml` の設定やコンパイラが変わって、コマンドラインが変わった場合もコンパイルし直します（[build.md](../specs/build.md#変更の判定)）。
- 更新時刻だけでなく内容も比べるので、バックアップから古いファイルを戻した場合も見逃しません。
- ビルドを始める直前（2 秒以内）に保存したファイルは、次のビルドでもう一度コンパイルされます。コンパイラが保存の前と後のどちらの内容を読んだか、時刻からは分からないためです（同じ節）。
- 並列数は `-j` で決めます。既定は CPU のコア数です（[commands.md](../specs/commands.md#ビルド系コマンドと-lintbuild--run--check--test--lintで使えるもの)）。

## 実行する

`cuno run` は、`cuno build` と同じようにビルドしてから実行します（[commands.md](../specs/commands.md#cuno-run)）。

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
- プログラムがクラッシュしたときは、終了コードに名前を付けて示します（Linux と macOS ではシグナルの名前）。

  ```text
  error: `target\debug\app.exe` ended with exit code 0xC0000005, access violation
  ```

## 最適化してビルドする

`--release` を付けると、`release` プロファイルでビルドします。付けなければ `dev` プロファイルです（[build.md](../specs/build.md#プロファイル)）。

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

それぞれの値は `Cuno.toml` の `[profile.dev]` と `[profile.release]` で変えられます（[manifest.md](../specs/manifest.md#profilename)）。

```toml
[profile.release]
debug-info = true   # release でもデバッガで追えるようにする
lto = true
```

`--release` は `cuno test` と `cuno check` にも使えます。

## できたものの置き場所

ビルドしたものは `target/` に置かれます（[build.md](../specs/build.md#出力先ディレクトリ)）。

```text
target/
├── debug/            # dev プロファイル
│   ├── app.exe
│   ├── obj/app/      # オブジェクトファイル
│   └── test/app/     # cuno test のビルド
└── release/          # release プロファイル
```

- 置き場所は変えられます。次の順に、先にあるものが優先されます: `--target-dir`、環境変数 `CUNO_TARGET_DIR`、`.cuno/config.toml`、`Cuno.toml` の `[build] target-dir`、ユーザー単位の `config.toml`、既定の `target/`（同じ節）。
- `.gitignore` には、`cuno new` が `target/` を書いています（[commands.md](../specs/commands.md#生成するもの)）。

## 型と文法だけを確かめる

`cuno check` は、オブジェクトを作らずリンクもせずに、コンパイルのエラーだけを確かめます。`cuno build` より速く終わります（[commands.md](../specs/commands.md#cuno-build--cuno-check)）。

```sh
cuno check               # プログラムのソース
cuno check --tests       # テストのビルド
cuno check --all-targets # 両方
```

```text
    Checking app v0.1.0 (msvc 19.52.37029)
    Finished `dev` profile [unoptimized + debuginfo] in 0.28s
```

MSVC では、`cuno check` はリンクしないだけで、ビルドと同じコンパイルをします。MSVC の構文だけの確認（`/Zs`）では出ない診断があり、`check` が通ってもビルドが失敗しうるためです。続く `cuno build` はリンクだけをします（同じ節）。

## 消す

```sh
cuno clean            # target/ をすべて消す
cuno clean --release  # target/release/ だけを消す
```

```text
     Removed 28 files
```

cuno は、自分で作った出力先にだけ印（`.cuno-target`）を置き、印のないディレクトリは消しません。`target-dir` を書き間違えても、ほかのディレクトリが消えることはありません（[commands.md](../specs/commands.md#cuno-clean)）。

## 複数の実行ファイル

`src/bin/` の直下に置いたソースは、1 つずつ別の実行ファイルになります。名前はファイル名です（[manifest.md](../specs/manifest.md#bin)）。

```text
src/
├── main.cpp       # 実行ファイル app（パッケージ名）
├── calc.cpp       # パッケージ本体。どの実行ファイルにもリンクされる
└── bin/
    └── tool.cpp   # 実行ファイル tool
```

- `src/main.cpp` と `src/bin/` 以外のソースはパッケージ本体で、すべての実行ファイルとテストにリンクされます（[project-layout.md](../specs/project-layout.md#エントリファイルとパッケージ本体)）。
- 実行ファイルが複数あるとき、`cuno run` には `--bin` で選びます。選ばなければ、候補を示してエラーになります（終了コード 2）。

  ```text
  error: several executables can be run; choose one with --bin
  help: available: app, tool
  ```

- 名前や場所を自分で決めるなら `Cuno.toml` に `[[bin]]` を書きます。`[[bin]]` を 1 つでも書くと、`src/bin/` の自動検出は止まり、書いたものだけが実行ファイルになります（[manifest.md](../specs/manifest.md#bin)）。

  ```toml
  [[bin]]
  name = "game"
  path = "src/main.cpp"
  subsystem = "windows"   # Windows でコンソールの窓を出さない
  ```

## 予定

- 独自のプロファイル（`[profile.<name>]` の `inherits` と `--profile <name>`）: 予定（M9、[roadmap.md](../roadmap.md#m9-ide-連携とビルドの効率化)）。いまの `--profile` は `dev` と `release` だけを受け付けます。
- ビルドの高速化（ビルドキャッシュ、プリコンパイルヘッダ、ユニティビルド）: 予定（M9、[roadmap.md](../roadmap.md#m9-ide-連携とビルドの効率化)）。
- `--target` によるクロスコンパイル: 予定（時期未定、#619）。いまは指定するとエラーになります。
