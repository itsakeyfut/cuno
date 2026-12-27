# cuno 自体の配布と運営

cuno 自体をどう配布し、どう運営するかを決める。ライセンス、インストール方法、管理ディレクトリ、ネットワークからの取得、自己更新、バージョンとリリースの流れ、貢献の受け入れを扱う。

## ライセンス

**MIT と Apache-2.0 のデュアルライセンス**（利用者がどちらかを選べる）。

- 理由: `cuno/test.h` などの同梱ヘッダは利用者のコードと一緒にコンパイルされるため、ゲーム会社などが製品開発に使っても問題にならない緩いライセンスである必要がある。Apache-2.0 の特許条項は企業にとっての安心材料になる。

## 配布形態

**単一バイナリ**。`cuno/test.h` などの同梱ヘッダもバイナリに埋め込み、初回実行時に cuno の管理ディレクトリへ展開する。

## インストール方法

- GitHub Releases でバイナリを配布する。
  - リリースごとに `v<バージョン>` のタグを付け、`CHANGELOG.md` のそのバージョンの節をリリースノートにする。
  - 添付するのは `cuno-<バージョン>-x86_64-pc-windows-msvc.zip`（`cuno.exe`、`README.md`、`LICENSE-MIT`、`LICENSE-APACHE` を直下に置く）と、その SHA-256 を書いた `cuno-<バージョン>-x86_64-pc-windows-msvc.zip.sha256`。
  - バイナリにコード署名はしない。初めて実行するときに Windows の SmartScreen が警告することがある。
    - 理由: 証明書の取得と管理が要り、それがリリースの前提になる。winget などに対応するときに、あらためて検討すると考えている。
  - zip、その `.sha256`、`install.ps1` には、GitHub のビルドの出どころの証明（build provenance attestation）を付ける。次のコマンドで、このリポジトリのリリースのワークフローが作ったものかを確かめられる。

    ```text
    gh attestation verify cuno-<バージョン>-x86_64-pc-windows-msvc.zip -R itsakeyfut/cuno --signer-workflow itsakeyfut/cuno/.github/workflows/release.yml
    ```

    - 理由: `.sha256` は zip と同じ場所から配るので、配布元が書き換えられると両方とも書き換えられる。証明は GitHub が記録するもので、配布物と別に確かめられる。
    - `--signer-workflow` がないと、このリポジトリのどのワークフローの証明でも通る。
    - `install.ps1` はこれを確かめない（`gh` を必須にしないため）。
  - 正式版のリリースでは、全クレートを crates.io にも公開する（`cargo install --locked cuno` で入る）。候補版は crates.io に出さない（[リリースの流れ](#リリースの流れ)）。
- Windows: PowerShell のワンライナー（[下記](#powershell-のワンライナー)）。winget / Scoop での配布は未実装。
- Linux・macOS: シェルのワンライナー（[下記](#シェルのワンライナーlinuxmacos)）。
  - リリースには `cuno-<バージョン>-x86_64-unknown-linux-musl.tar.gz` と `cuno-<バージョン>-aarch64-apple-darwin.tar.gz`（どちらも `cuno`、`README.md`、`LICENSE-MIT`、`LICENSE-APACHE` を直下に置く）と、それぞれの `.sha256`、`install.sh` も添付し、Windows のものと同じく証明を付ける。
- Rust 利用者向け: `cargo install --locked cuno`。
  - 理由: `--locked` を付けるのは、cuno がテストした依存のバージョン（公開するパッケージに含まれる `Cargo.lock`）で入れるため。付けなければ、cargo は入れる時点で最新の互換バージョンを選び、試していないバージョンや、悪意のある更新を含むバージョンが入りうる。

## 管理ディレクトリ

管理ディレクトリは、全 OS で `~/.cuno`（Windows は `%USERPROFILE%\.cuno`）。

- 理由: 場所が 1 か所で説明しやすく、消すのも簡単。OS 流の場所（Windows の `%LOCALAPPDATA%`、Linux の XDG）は作法に沿うが、OS ごとに場所が変わり分散するため採用しない。

Linux の `~` は環境変数 `HOME` で、`USERPROFILE` は読まない。

- 理由: WSL などで Windows の `USERPROFILE` が Linux に引き継がれていると、`install.sh` が入れた場所と cuno が消す場所が食い違う。

環境変数 `CUNO_HOME` で変更できる（cargo の `CARGO_HOME` と同じ）。絶対パスで書く。相対パスや、Windows でドライブに依存するパス（`/x`、`C:x`）はエラー（終了コード 3）。

- 理由: 相対パスを許すと、cuno を実行するディレクトリによって管理ディレクトリ（とユーザー単位の設定）が変わってしまう。

| 中身 | 内容 |
|---|---|
| `config.toml` | ユーザー単位の設定（[設定ファイルの仕様](manifest.md)） |
| `bin/` | cuno 本体（PowerShell のワンライナー等、cuno 自身のインストーラで入れた場合。`cargo install` で入れた場合は cargo の場所に置かれ、`cuno self update` も cargo での更新を案内する） |
| `include/<cuno のバージョン>/` | 同梱ヘッダの展開先。cuno のバージョンごとに分け、cuno を更新しても既存プロジェクトのビルドが壊れないようにする |
| `registry/` | レシピインデックス |
| `sources/` | 依存のソース |
| `builds/` | ビルド済み依存のキャッシュ |
| `tools/` | レシピのビルドに使う、バージョンを固定した CMake と Ninja（[依存ライブラリの仕様](dependencies.md#ビルド)） |
| `toolchains/` | 自動インストールしたコンパイラ（未実装） |

同梱ヘッダは、ビルドするコマンドがビルドの前に書き出す。中身が同じファイルは書き直さない。書き出せない場合はエラー（終了コード 3）。

### PowerShell のワンライナー

```text
powershell -c "irm https://github.com/itsakeyfut/cuno/releases/latest/download/install.ps1 | iex"
```

`install.ps1` はリポジトリの直下に置き、リリースごとに zip と一緒に添付する。URL は常に最新のリリースのものを指す。

- 理由: スクリプトとバイナリが必ず同じリリースのものになる。`main` のスクリプトを配ると、リリース前の変更が公開済みのリリースと食い違いうる。

手順は次のとおり。

1. 管理ディレクトリを決める。`CUNO_HOME` があればそれ（cuno と同じく、絶対パスでなければエラーで何もしない）、なければ `%USERPROFILE%\.cuno`。
2. 最新のバージョンを、`https://github.com/itsakeyfut/cuno/releases/latest` の転送先（`…/releases/tag/v<version>`）から知る。
3. zip と `.sha256` を一時ディレクトリにダウンロードし、SHA-256 を照合する。
4. zip から `cuno.exe` を取り出し、`<管理ディレクトリ>\bin\cuno.exe` に置く。すでにあれば置き換える。
5. `<管理ディレクトリ>\bin` がユーザーの `PATH`（レジストリの `HKCU\Environment` の `Path`）になければ末尾に足し、変更をほかのプロセスに知らせる。値の種類（`REG_EXPAND_SZ`）と、`%USERPROFILE%` など展開前の書き方はそのまま残す。
6. 入れたバージョンと場所を表示し、新しく開いた端末で `cuno` が使えることを伝える。

失敗したら、一時ディレクトリを消し、置いてあった `cuno.exe` と `PATH` は変えずに、エラーを表示して止まる。照合が合わないときも、何も置かない。

保存した `install.ps1` を実行するときは、引数を渡せる（`irm … | iex` では渡せない）。

- `-Version <x.y.z>`: 入れるバージョン。手順 2 を飛ばす。
  - 候補版（`x.y.z-rc.n`）も指定できる。候補版を試すには、これで指定する。
- `-Releases <URL>`: リリースを取得する場所。既定は `https://github.com/itsakeyfut/cuno/releases`。
  - zip は `<URL>/download/v<version>/` から取得する。
  - 社内のミラーや、インストーラのテストに使う。
  - `https://` か `file://` でなければエラー（照合する SHA-256 も同じ場所から取るので、途中で書き換えられうる `http://` は受け付けない）。

ダウンロードには cuno と同じく `curl.exe` を使い（[ダウンロード](#ダウンロード)）、zip は `tar.exe` で展開する。どちらも Windows に標準で入っているものを `%SystemRoot%\System32` から呼ぶ。

- 理由: PowerShell 5.1 の `curl` は `Invoke-WebRequest` の別名で、`PATH` の先に Git for Windows のツールがあると、zip を読めない GNU tar が見つかる。

### シェルのワンライナー（Linux・macOS）

```text
curl --proto '=https' --tlsv1.2 -fsSL https://github.com/itsakeyfut/cuno/releases/latest/download/install.sh | sh
```

`install.sh` は `install.ps1` と同じくリポジトリの直下に置き、リリースごとに添付する。POSIX の `sh` で動く。

手順は `install.ps1` と同じ（管理ディレクトリは `CUNO_HOME` か `~/.cuno`、最新のバージョンを知る、tar.gz と `.sha256` を照合する、`cuno` を `<管理ディレクトリ>/bin/cuno` に置く）。違うのは `PATH` の足し方だけ。

- `<管理ディレクトリ>/env` に、`<管理ディレクトリ>/bin` が `PATH` になければ先頭に足す `sh` のスクリプトを書く。
  - 理由: ディストリビューションのパッケージなどで別の `cuno` が `PATH` の先にあっても、入れた `cuno` が使われるようにする。末尾に足すと、入れたバージョンと違う `cuno` が黙って動く。
- `~/.profile`・`~/.bashrc`・`~/.zshenv` のうち、あるものすべてに、それを読む 1 行（`. "<管理ディレクトリ>/env"`）を、まだなければ足す。`cuno self uninstall` はこの行を消す。

理由: Windows で `PATH` を書き換えるのと同じく、入れたら新しい端末ですぐ使える。足すのは 1 行だけで、何をしたかを表示する。

保存した `install.sh` には、`--version <x.y.z>` と `--releases <URL>` を渡せる（`install.ps1` の `-Version`・`-Releases` と同じ）。パイプで実行するときは `sh -s -- --version <x.y.z>`。

ダウンロードと展開には `PATH` の `curl` と `tar` を使い、照合には `sha256sum` か `shasum -a 256` を使う。どれかがなければ、何も置かずにエラーで止まり、足りないものの名前を表示する。照合を飛ばすことはしない。

Linux の cuno は musl で静的にリンクする（`x86_64-unknown-linux-musl`）。

- 理由: どのディストリビューションでも、glibc のバージョンに関係なく 1 つのファイルで動く（[コンセプト](../concept.md) の設計原則 7）。cuno は計算をほとんどせずにほかのプログラムを起動するので、musl のメモリ確保の遅さは効かない。

macOS の cuno は arm64（`aarch64-apple-darwin`）。`install.sh` は `uname` で macOS の arm64 を見分けて、その tar.gz を取る。ほかの macOS（Intel）は、何も置かずにエラーで止まる。

macOS の cuno には、Apple の Developer ID での署名と公証（notarization）をしない。arm64 のリンカが付ける ad-hoc の署名だけで配る。

- 理由: `install.sh` も `cuno self update` も `curl` で取得するので、ファイルに隔離の属性（`com.apple.quarantine`）が付かず、Gatekeeper は起動を止めない。署名と公証には Apple Developer Program への登録（年間の費用）と、証明書を CI の秘密として持つことが要る。
- ブラウザで tar.gz を落として展開したものは、隔離の属性が付いて起動を止められる。その場合は `xattr -d com.apple.quarantine <cuno のパス>` で外すか、ワンライナーで入れるよう、インストールの説明に書く。

## ダウンロード

cuno がネットワークから取得するとき（`cuno self update`、依存管理の取得）は、`curl` を起動する。Windows では、Windows 10 1803 以降に標準で入っている `%SystemRoot%\System32\curl.exe` を場所で指して使い、それがなければ `PATH` で見つかる `curl.exe` を使う。

- 理由: `PATH` の先に古い curl（Git for Windows のもの）があると、それが使われてしまう。Windows 標準のものを消された環境でも、利用者が入れた curl で動くよう、`PATH` も探す。
- 理由: Windows の `curl.exe` は Windows の証明書ストアで TLS を検証し、`HTTPS_PROXY` などのプロキシの環境変数にも従う。会社のプロキシや TLS の検査の下でも、利用者が設定を足さずに動く。Rust の HTTP ライブラリを組み込むと、これらを cuno が自前で扱うことになり、バイナリも大きくなる。

Linux では `PATH` の `curl` を使う。展開に使う `tar` も同じ。

どちらにもなければエラー（終了コード 3）で、`help:` に、Windows 10 1803 以降に入っていること、なければ `winget install cURL.cURL` で入れられることを書く。Linux では、`help:` にディストリビューションのパッケージで入れるよう書く。macOS では、curl と tar は OS に含まれるので、`PATH` に置くよう書く。`tar` がないとき、Linux で `.zip` を展開する `unzip` がないときも同じ。

`curl` は最初の引数に `-q` を付けて起動し、利用者の設定ファイル（`.curlrc`）を読ませない。

- 理由: `.curlrc` には、証明書の検証を外す `insecure` や、別の接続先を書ける。ダウンロードしたものを確かめるのは cuno で、その前提を設定ファイルが黙って変えないように。
- プロキシは、`.curlrc` ではなく環境変数（`HTTPS_PROXY` など）で渡す。`.curlrc` にだけプロキシや証明書を書いた環境では、ダウンロードは curl のエラーで失敗する。

`https://` だけを使い、転送先も `https://` に限る。接続に 30 秒、または 30 秒続けて 1 バイト毎秒より遅ければ、止めて失敗とする（ダウンロード全体の時間は区切らない）。

- 理由: 応答しない接続で cuno が止まり続けないように。遅くても進んでいる大きなダウンロードは止めない。

ダウンロードに失敗したら（HTTP のエラーを含む）エラー（終了コード 3）で、URL と `curl` のエラーを示す。

## 自己更新

`cuno self update` で最新のリリースに更新する（[コマンドの仕様](commands.md#cuno-self-update)）。

入れ方は、実行中の `cuno.exe`（Linux では `cuno`）の場所で見分ける（パスの同一性で比べる）。Linux では、下の `\bin\cuno.exe` を `/bin/cuno` と読む。

- `<管理ディレクトリ>\bin\cuno.exe`: cuno 自身のインストーラ（ワンライナー）で入れたもの。cuno が更新・削除する。
- `<CARGO_HOME>\bin\cuno.exe`（`CARGO_HOME` がなければ `%USERPROFILE%\.cargo`、Linux では `~/.cargo`）: `cargo install` で入れたもの。cargo で更新・削除するよう案内する。
- 2 つが同じ場所なら（`CARGO_HOME` と管理ディレクトリが同じ）、cuno 自身のインストーラで入れたものとして扱う。
- それ以外（zip を手で展開したものなど）: cuno は自分を書き換えず、ワンライナーで入れ直すよう案内する。

理由: インストーラが入れ方を記録すると、記録と実際の場所が食い違ったとき（別の場所の cuno から実行したときなど）に、違う `cuno.exe` を書き換えうる。場所で見分ければ、食い違う記録がない。

アンインストールは `cuno self uninstall`（[コマンドの仕様](commands.md#cuno-self-uninstall)）。

## cuno 自体の対応環境

Windows x64、Linux x64、macOS（arm64）に対応する。macOS の Intel（x86_64）は対象にしない。

## バージョン方針

cuno 自体はセマンティックバージョニング。

リリースするバージョンは、正式版の `x.y.z` と、その候補版の `x.y.z-rc.n`（`n` は 1 からの整数）だけ（[リリースの流れ](#リリースの流れ)）。ほかのプレリリースの形やビルドメタデータ付きのバージョンは出さない。`0.0.0` は「まだリリースしていない」を表し、リリースしない。

- 理由: プレリリースの並び順（`0.2.0-rc.1` は `0.2.0` より前）は、バージョンを比べる道具によって扱いが割れる。形を一つに絞り、候補版を比べるのは cuno のリリース用スクリプトと cuno 自身だけにする。候補版は crates.io に出さず、GitHub は候補版を最新のリリースにしないので、cargo とインストーラが候補版を選ぶことはない。

1.0 以降は `Cuno.toml` の後方互換を保証する（古い `Cuno.toml` が新しい cuno でそのまま動く）。

1.0 にするかどうかは、実務での採用が報告された時点で検討すると考えている。マイルストーンの完了だけでは 1.0 にしない（[ロードマップ](../roadmap.md)）。

## リリースの流れ

- バージョンは `Cargo.toml` の `[workspace.package].version` で、全クレートが同じバージョンを持つ。「すでに出したバージョン」は、リポジトリの `v*` タグで判断する。
- リリースするバージョンごとに `release-<x.y.z>` のブランチを切る。新しいマイナーバージョン（`0.3.0` など）は `main` から、パッチバージョンは同じ系統（`x.y`）で最後に出したバージョンのブランチから切る（`0.2.2` なら `release-0.2.1`）。
- バージョンの番号と `CHANGELOG.md` の節は、release ブランチで書く。それ以外の修正は、すべて先に `main` へ PR で入れ、必要なものを release ブランチへ cherry-pick する。
  - 理由: `main` にない修正がリリースにだけ入ると、次のバージョンでその修正が消える。
- 正式版の前に、候補版 `<x.y.z>-rc.<n>` を出す。番号は `rc.1` から始め、1 ずつ増やす。候補版で直すものが見つかれば、修正を取り込んで次の候補版を出す。
  - release ブランチの `CHANGELOG.md` には、そのバージョンの節を一つだけ置き、見出しを出す候補版に合わせて `## [<x.y.z>-rc.<n>]` と書き換える。修正を取り込んだら、その節に書き足す。
  - 直すものがなくなったら、最後の候補版と同じ内容で、バージョンの番号から `-rc.<n>` を外し、節の見出しを `## [<x.y.z>]` に変えたものを、正式版として出す。
- 候補版は GitHub Releases にプレリリースとして出し、正式版と同じものを添付する。
  - タグは `v<x.y.z>-rc.<n>`、zip は `cuno-<x.y.z>-rc.<n>-x86_64-pc-windows-msvc.zip` と、その `.sha256`、`install.ps1`。Linux 用は `cuno-<x.y.z>-rc.<n>-x86_64-unknown-linux-musl.tar.gz`、macOS 用は `cuno-<x.y.z>-rc.<n>-aarch64-apple-darwin.tar.gz` と、それぞれの `.sha256`、`install.sh`。
  - リリースノートはその時点の節。
  - crates.io には出さない。
    - 理由: crates.io のバージョンは取り消せず、候補のたびに全クレート分のバージョンが残る。
  - GitHub はプレリリースを最新のリリースにしないので、PowerShell のワンライナーと `cuno self update` は、バージョンを指定しない限り候補版を取らない。
- 公開は、release ブランチで release ワークフローを手で実行して始める。

  ```text
  gh workflow run release.yml --ref release-0.2.0
  ```

  - 候補版も正式版も、公開の前に `crates-io` 環境でオーナーの承認を待つ。
  - 承認の後、正式版なら crates.io に公開し、次にタグを付け、最後に GitHub のリリースを作る。候補版は、タグを付けてから GitHub のリリースを作る。
  - 途中で止まったら、同じブランチの同じコミットでもう一度実行すれば、終わっていないところから続ける。このコミットに付いた同じバージョンのタグで、GitHub のリリースがまだ公開されていないものは、その続きとして扱い、下の「すでに出したバージョン」にも最新かどうかの比較にも数えない。
- 次のどれかに当たれば、何も公開せずに失敗する。
  - ブランチの名前が `release-<x.y.z>` の形でない。
  - `Cargo.toml` のバージョンが `x.y.z` でも `x.y.z-rc.n` でもない、または、その `x.y.z` がブランチ名のバージョンと違う。各部分は 0 で始まらない 9 桁までの 10 進数（0 そのものは可）で、`n` は 1 以上。
  - `CHANGELOG.md` に、`Cargo.toml` のバージョンと同じ見出しの節がない、または、その節が空。
  - 同じ系統で、その `x.y.z` 以上の正式版をすでに出している。出そうとしているのが候補版でも正式版でも同じ。
  - 候補版の番号が、そのバージョンで出した最後の候補版の次ではない（最初は `rc.1`）。
  - 正式版の前に、そのバージョンの候補版を一つも出していない、または、最後の候補版の GitHub のリリースが公開されていない。
  - 正式版のコミットと最後の候補版のタグとで、`CHANGELOG.md` のほかに違うファイルがある。ただし `Cargo.toml` と `Cargo.lock` は、候補版のバージョン（`"x.y.z-rc.n"`）を正式版のバージョン（`"x.y.z"`）に書き換えたほかに違いがなければよい。
    - 理由: 最後の候補版の後に入れた修正が、試されないまま正式版に入らないようにする。
  - `install.sh` のテストが、Linux か macOS で通らない。
    - 理由: リリースは CI の結果を待たずに `install.sh` を添付する。壊れた `install.sh` を添付しないため、公開の前に同じテストを動かす。
- `v` で始まるタグのうち、`v<x.y.z>` と `v<x.y.z>-rc.<n>` の形でないものは、すでに出したバージョンに数えない。ただし、この形で 9 桁を超える部分を持つタグがあれば、すでに出したバージョンを見落とさないよう、何も公開せずに失敗する。
- 正式版は、すでに出したどの正式版よりも高いバージョンのときだけ、最新のリリースにする。それ以外（`0.3.0` の後の `0.2.1` など）は、最新のリリースにしないと GitHub に明示する。
  - 理由: ワンライナーは最新のリリースを入れるので、古い系統のパッチバージョンが最新になると、新しく入れる人に古い系統が入る。GitHub は、何も指定しなければ新しく作ったリリースを最新にする。
- crates.io への公開では、cuno のクレートとその依存のビルドスクリプトや手続きマクロを、公開の資格情報を持ったまま実行しない。
  - ビルドの確認は、資格情報を持たない別のジョブで先に行う。
  - 公開に使う release-plz も、資格情報を持ったジョブの中でビルドしない。公式のリリースのビルド済みバイナリを、ワークフローに書いた SHA-256 で照合してから使う（照合できなければ公開しない）。
    - この照合が見つけるのは、書いた後に差し替えられたバイナリで、書いた時点で悪意のあったリリースではない。
- crates.io への公開は、ふだんは Trusted Publishing で、資格情報を持たずに行う。
  - ただし Trusted Publishing はクレートの最初のバージョンを出せないので、前の正式版の後に足したクレートを含む正式版では、オーナーが新しいクレートを公開できる crates.io の API トークンを `crates-io` 環境の `CARGO_REGISTRY_TOKEN` に置いてから走らせる。公開の後、新しいクレートに Trusted Publishing を設定し、トークンを消す。
  - トークンを置かずに走らせると、クレートは依存の順に公開されるので、新しいクレートのところで失敗し、それより前のクレートだけが公開された状態になる。そのときは、オーナーが残りのクレートを release ブランチの同じコミットから依存の順に手で公開し、新しいクレートに Trusted Publishing を設定してから、ワークフローをもう一度走らせてタグとリリースを作る。
    - 理由: 新しいクレートが加わる正式版はまれで、正式版は毎回オーナーの承認を経て走る。置き忘れを防ぐ確認をワークフローに足すと、crates.io に問い合わせられないときに、新しいクレートのない正式版まで止まる。
- 正式版を出したら、その `CHANGELOG.md` の節を、オーナーが `main` へ PR で戻す。そのバージョンがすでに出したどの正式版よりも高ければ、バージョンの番号も戻す。
  - 候補版の番号と候補版の見出しは `main` に入れない。
  - `main` は、リリースとリリースの間、出した正式版のうち最も高いバージョンの番号を持つ。

## 貢献の受け入れ

- GitHub の Issue / PR で受け付ける。
- CONTRIBUTING.md は未実装。置くときは、コンパイラ追加手順（[ツールチェーンの仕様](toolchain.md)）を含める。

## 未決

- 行動規範（Code of Conduct）、DCO / CLA の要否
