---
layout: home
hero:
  name: cuno
  text: C/C++ 開発を、もっと軽やかに
  tagline: ビルド、実行、テスト、整形、静的解析。必要なのは Cuno.toml ひとつと cuno コマンドだけ。
  actions:
    - theme: brand
      text: はじめる
      link: /ja/guides/getting-started
    - theme: alt
      text: ガイドを見る
      link: /ja/guides/README
    - theme: alt
      text: GitHub
      link: https://github.com/itsakeyfut/cuno
features:
  - title: Cuno.toml ひとつで完結
    details: CMakeLists.txt も .clang-format も .clang-tidy も要りません。書いた設定は MSVC、Clang、GCC それぞれのフラグに変わります。OS、コンパイラ、プロファイルごとの上書きも思いのままです。
  - title: コンパイラはおまかせ
    details: マシンにある MSVC、Clang、GCC を見つけて使います。Windows では Visual Studio の環境も自動で整うので、開発者コマンドプロンプトを開く必要はありません。
  - title: テストはすぐに書ける
    details: テストフレームワークの導入は不要です。C でも C++ でも、コードのすぐ横にテストを書いて cuno test を実行するだけ。
  - title: 整形も静的解析もコマンドひとつ
    details: cuno fmt で clang-format、cuno lint で clang-tidy。ルールは Cuno.toml に書きます。
  - title: ライブラリは cuno add で
    details: SDL3、GLFW、Dear ImGui、box2d などはコマンドひとつで追加できます。Git、URL、パスの依存も扱え、Cuno.lock に記録するので、いつビルドしても同じものを使います。
  - title: ゲーム開発のために
    details: 例外と RTTI を切る、C ランタイムを実行ファイルに組み込む。ゲームに欲しい設定がすぐに使えます。開発は Windows を最優先にしています。
---
