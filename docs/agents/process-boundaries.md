# プロセスの境界と実行時の制約

client（DLL）・server・ui・launcher は別プロセスとして配布・実行されるため、次の制約は片側だけ変えると実行時にしか壊れない。

- C ランタイムは `.cargo/config.toml` で静的にリンクする（インストーラーは Visual C++ 再頒布パッケージを入れない）。C++ の部品を足すときも静的ランタイムでそろえる。
- 常駐（launcher・server・ui）は昇格させない。配信ビルドの ui.exe だけが uiAccess のマニフェストを持つ（`crates/ui/build.rs`、`KUZUKEY_SIGN=1` のとき）。署名して Program Files に置かないと起動できないので、launcher は ShellExecute で起動する。開発ビルドは UIAccess なしで動く（昇格して起動したときは `uiaccess.rs` が得る）。
- ログオンタスク（「KuzuKey Startup」「KuzuKey Update」、`installer/*.xml`）は `launcher.exe` を直接起動する。VBScript（`wscript` と `.vbs`）は、無効にした・取り除いた Windows では動かないので使わない。そのため配信版の launcher と ui は窓を持たない exe（`windows_subsystem`）で、コンソールの exe の server は `CREATE_NO_WINDOW` で起動する。タスクのプロセスが常駐の launcher そのものになるので、タスクは電源・アイドルで止めず（`StopIfGoingOnBatteries`・`StopOnIdleEnd` は false）、利用者ごとに並べて起動する（`Parallel`。同じセッションの重なりは launcher の mutex が防ぐ）。server も自分の mutex（`shared::instance`）を持ち、重ねて起動したものは終える。
- client の DLL はエクスプローラーなど全アプリに読み込まれる。`panic!`・`todo!`・`unwrap` の失敗はデスクトップ全体を巻き込むので、client 側ではエラーを戻り値で扱う（経緯は `crates/client/docs/memo.md`）。
- client は、ほかのプログラムを直接起動しない。AppContainer のアプリでは起動できず、昇格したアプリからは昇格して起動してしまうので、server に頼む（入力モードのアイコンのメニューから設定アプリを開く `OpenSettings`）。パイプはどのアプリからもつながるので、server は起動するパスや引数を受け取らない。
- 学習を全部消す `UpdateConfig(reset_learning)` は、呼び出し元の exe が server の隣の設定アプリで、AppContainer や低い整合性でないときだけ受ける（`tauri dev` の設定アプリは断られる）。同じ利用者の通常の権限のプログラムは学習のファイルを直接消せるので、それを防ぐものではない。1 語を消す `ForgetCandidate` は、どのアプリの中の client も使うので絞らない。
- launcher は ui.exe が終わったら起動し直す（3 秒後。起動から 1 分以内に落ちたときは 6 秒から倍々に 30 分まで空ける。インストーラーの実行中とサインアウト中は待ち、server の終了後はしない）。server は起動し直さない。
- 言い換えの推論は、server が自分の exe を `--rewrite-worker` で子プロセスとして起動して行う（昇格しない。`CREATE_NO_WINDOW`・通常より下の優先度）。llama.cpp の異常終了は Rust で受け止められず、launcher は server を起動し直さないので、server の中では読み込まない。子は標準入出力で server とだけ話し、ログを書かず、server が終われば（標準入力の EOF）終わる。モデルのパスは引数や要求で受け取らない（[docs/design/rewrite.md](../design/rewrite.md)）。
- ui から client へ戻る道は、言い換えの一覧と「置き換える」のクリック、変換の候補の×だけです。ui は `RegisterWindowMessageW("KuzuKeyChooseCandidate")` の番号のメッセージを、client の message-only 窓へ `PostMessage` する。名前は client と ui でそろえる。昇格したアプリには届かないので、client はこの窓のこのメッセージだけを `ChangeWindowMessageFilterEx` で許可する（許可を広げない）。本文は運ばず、受けた側は世代と添字を確かめてから使う。
- 「言い換え」ボタンは client の DLL が自分の窓で描く（全アプリの中で動くので、窓プロシージャは `guard` で包み、GDI だけを使う。理由は [docs/design/rewrite.md](../design/rewrite.md)）。
- IPC の契約（`crates/shared/*.proto` と名前付きパイプ `kuzukey_server_<セッション ID>` / `kuzukey_ui_<セッション ID>`。名前と接続は `shared::pipe`）を変えるときは、client・server・ui を同時に合わせる。
- 更新後も開いているアプリは旧 DLL のままで、途中で止まった導入では exe の版も混ざる。`.proto` は項目の追加だけにし、番号と意味を変えない。
