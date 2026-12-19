# プロセスの境界と実行時の制約

client（DLL）・server・ui・launcher は別プロセスとして配布・実行されるため、次の制約は片側だけ変えると実行時にしか壊れない。

- C ランタイムは `.cargo/config.toml` で静的にリンクする（インストーラーは Visual C++ 再頒布パッケージを入れない）。C++ の部品を足すときも静的ランタイムでそろえる。
- 常駐（launcher・server・ui）は昇格させない。配信ビルドの ui.exe だけが uiAccess のマニフェストを持つ（`crates/ui/build.rs`、`KUZUKEY_SIGN=1` のとき）。署名して Program Files に置かないと起動できないので、launcher は ShellExecute で起動する。開発ビルドは UIAccess なしで動く（昇格して起動したときは `uiaccess.rs` が得る）。
- ログオンタスク（「KuzuKey Startup」「KuzuKey Update」、`installer/*.xml`）は `launcher.exe` を直接起動する。VBScript（`wscript` と `.vbs`）は、無効にした・取り除いた Windows では動かないので使わない。そのため配信版の launcher と ui は窓を持たない exe（`windows_subsystem`）で、コンソールの exe の server は `CREATE_NO_WINDOW` で起動する。タスクのプロセスが常駐の launcher そのものになるので、タスクは電源・アイドルで止めず（`StopIfGoingOnBatteries`・`StopOnIdleEnd` は false）、利用者ごとに並べて起動する（`Parallel`。同じセッションの重なりは launcher の mutex が防ぐ）。
- client の DLL はエクスプローラーなど全アプリに読み込まれる。`panic!`・`todo!`・`unwrap` の失敗はデスクトップ全体を巻き込むので、client 側ではエラーを戻り値で扱う（経緯は `crates/client/docs/memo.md`）。
- client は、ほかのプログラムを直接起動しない。AppContainer のアプリでは起動できず、昇格したアプリからは昇格して起動してしまうので、server に頼む（入力モードのアイコンのメニューから設定アプリを開く `OpenSettings`）。パイプはどのアプリからもつながるので、server は起動するパスや引数を受け取らない。
- IPC の契約（`crates/shared/*.proto` と名前付きパイプ `kuzukey_server_<セッション ID>` / `kuzukey_ui_<セッション ID>`。名前と接続は `shared::pipe`）を変えるときは、client・server・ui を同時に合わせる。
