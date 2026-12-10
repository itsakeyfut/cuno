---
layout: home
hero:
  name: cuno
  text: C/C++ のビルドを 1 つのファイルで
  tagline: ビルド・実行・テスト・整形・静的解析を、1 つの Cuno.toml から。MSVC、Clang、GCC で。
  actions:
    - theme: brand
      text: ガイドを読む
      link: /ja/guides/README
    - theme: alt
      text: GitHub
      link: https://github.com/itsakeyfut/cuno
features:
  - title: 1 つの設定ファイル
    details: Cuno.toml に書いた設定が、どのコンパイラのフラグにもなります。コンパイラごと、OS ごと、プロファイルごとに上書きできます。
  - title: コンパイラを選ばない
    details: MSVC（cl）、Clang（clang / clang-cl）、GCC を見つけて使います。Windows では Visual Studio の環境を自動で整えます。
  - title: テストも整形も同じコマンドで
    details: cuno test、cuno fmt、cuno lint。テスト用のヘッダは cuno に付いていて、取ってくるものはありません。
  - title: 依存ライブラリ
    details: Git、URL、パスの依存と、レシピで使う既存のライブラリ。取得したものは Cuno.lock に記録し、次のビルドも同じものを使います。
---
