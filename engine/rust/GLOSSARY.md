# 用語集

元のエンジンの用語、意味、Rust での名前。単位を移植するたびに足す。

| 元の用語 | 意味 | Rust での名前 |
| --- | --- | --- |
| Zenzai | GPT-2 系の小型言語モデル（zenz）で変換候補を評価・生成するニューラル変換。元の Windows ビルドは Zenzai なし（モデルを読めない）で、Rust の既定ビルドも同じ。llama.cpp で動かすのは feature `zenzai` | `conversion_algorithms::zenzai`（`Kana2Kanji::all_zenzai`・`ZenzaiCache`） |
| zenz | Zenzai が使う GGUF 形式のモデル。`Zenz` はモデルの持ち主（同じ場所なら共有） | `zenzai::zenz::zenz::Zenz`（`ZenzContext`・`ZenzError`） |
| anco | エンジンのコマンドラインツール（`Sources/CliTool`） | 未定 |
| LOUDS | 辞書の木構造の簡潔データ構造（`.louds` / `.loudschars2`）。`bits` は 64 ビットワードを上位ビットから並べ、末尾は 1 で埋める。ノード 0・1 は根の目印（文字 ID 0） | `dictionary_management::data_structure::Louds` |
| charID | 辞書の文字と ID の対応表（`charID.chid`。先頭から 1 文字ずつが ID 0, 1, 2, ...）。`[Character: UInt8]` | `HashMap<Character, u8>`（`DictionaryBuilder::char_id_map` で文字列から作る） |
| loudstxt3 | 辞書の中身（ruby・word・品詞 ID・コスト）を、LOUDS のノード番号 `shard * 2048 + local` の位置に置いたファイル。`[UInt16 件数][UInt32 開始位置 × 件数][各エントリ]`、エントリは `[UInt16 行数][行(UInt16 lcid, rcid, mid, Float32 score) × 行数][ruby\tword\t...]`。word が ruby と同じなら空の欄で省く | `Louds::parse_binary`（1 エントリ）・`Louds::parse_loudstxt3_binary`（ファイル）・`Loudstxt3Builder` |
| shard（シャード） | loudstxt3 を 2048 枠（`DictionaryBuilder.entriesPerShard`）ごとに分けたファイル（`<識別子><番号>.loudstxt3`） | `DictionaryBuilder::ENTRIES_PER_SHARD` |
| escapedIdentifier | 先頭文字をファイル名にする規則。UTF-16 のコード単位を 4 桁の大文字 16 進にして `_` でつなぎ `[` `]` で囲む（`あ` → `[3042]`）。`user`・`memory`・`user_shortcuts` はそのまま | `DictionaryBuilder::escaped_identifier` |
| DictionaryBuilder | DicdataElement の列を `.louds`・`.loudschars2`・`.loudstxt3` に書き出す。学習メモリ（`LearningMemory`）・ユーザー辞書が使う。`DicdataStore` はファイル名の `escapedIdentifier` を使う（`anco dict build` は移植しない） | `data_structure::DictionaryBuilder`（`Loudstxt3Builder`・`Row` は同じモジュール） |
| Character | Swift の書記素クラスタ 1 個（結合文字列を含む）。`==`・ハッシュは正規等価（NFC） | `swift_utils::Character` |
| PValue | 確率・コストの浮動小数。Windows では `Float32` | `kana_kanji_converter::PValue`（`f32`） |
| DicdataElement | 辞書の 1 項目（word・ruby・lcid・rcid・mid・value・adjust・metadata） | `dictionary_management::entry::DicdataElement` |
| CIDData / MIDData | よく使う品詞 ID・意味 ID の列挙（case 名は日本語のまま。BOS・EOS は `Bos`・`Eos`） | `entry::CIDData` / `entry::MIDData` |
| InputPiece / KeyElement / ValueElement | 入力方式の表のキー・値の要素（`.piece(.character)`・`.any1` など） | `input_tables::InputPiece` / `KeyElement` / `ValueElement` |
| PieceMap | 入力方式の表（ローマ字・AZIK・JIS かな・US かな）。入れた順を保つ辞書 | `input_tables::InputTableMap` |
| ComposingText | ユーザ入力（`input`）・変換対象文字列（`convertTarget`）・カーソルを同時に持つ構造体 | `input_management::ComposingText` |
| InputElement | `ComposingText` の入力 1 要素（`piece` と `inputStyle`） | `input_management::InputElement` |
| InputStyle | 入力方式（`direct`・`roman2kana`・`mapped(id:)`）。`frozen` は `mapped(.empty)` | `input_management::InputStyle`（`InputStyle::frozen()`） |
| InputTableID | 入力表の ID（既定の 4 つ・`empty`・`tableName`）。`tableName` は正規等価で比べる | `input_management::InputTableID` |
| InputTable | 入力方式の表と、末尾から引く接尾辞トライ。`apply` / `applied` で仮名へ変換する | `input_management::InputTable` |
| InputStyleManager | 入力表の登録先（シングルトン）、TSV の読み書きと形式検査 | `input_management::InputStyleManager`（`shared()`、`load_table`・`export_table`・`check_format`・`register_input_style`） |
| ComposingCount | 確定する量（`inputCount`・`surfaceCount`・`composite`）。元は ConverterAPI にあり、仮置き | `input_management::ComposingCount` |
| ZenzTokenizer | EfficientNGram と Zenzai が使う文字単位 BPE のトークナイザ（ku-nlp/gpt2-small-japanese-char、CC BY-SA 4.0） | `efficient_ngram::ZenzTokenizer` |
| added token | トークナイザの `[UNK]` `[PAD]` `<s>` `</s>`（ID 0〜3）。全文 encode では入力から切り出される | `ZenzTokenizer` 内 |
| 高速経路 | `ZenzTokenizer.encode` の既定。Unicode スカラーごとに encode してキャッシュする | `ZenzTokenizer::encode`（全文は `encode_slow`） |
| LearningMemory（長期学習） | 学習した語を `memory.louds`・`.loudschars2`・`.memorymetadata`・`memory{N}.loudstxt3` に保存する仕組み。更新は `.2` の一時ファイル→`.pause`→本体の上書き（louds が最後）→`.pause` の削除の順 | `dictionary_management::learning_memory::LongTermLearningMemory` |
| TemporalLearningMemoryTrie（一時学習） | 保存前の学習を持つメモリ上のトライ。子は入れた順（`IndexMap`） | `learning_memory::TemporalLearningMemoryTrie` |
| LearningManager | 長期・一時の学習を束ね、`update`・`save`・`reset_memory`・`forget` を持つ。`today` は差し替えられる時計 | `learning_memory::LearningManager` |
| `.pause` | 学習ファイルの書き換え中を示す印。残っていると壊れた状態とみなし、次の `merge`・初期化で回復する | `LongTermLearningMemory::memory_collapsed` |
| DicdataStore | 辞書の検索の入口（LOUDS の読み込み・前方一致・完全一致・予測・ユーザー辞書・学習の統合）。Swift の RefCell は `&mut self` にした | `dictionary_management::dicdata_store::DicdataStore` |
| DicdataStoreState | DicdataStore の可変な状態（ユーザー辞書の場所・学習・動的ユーザー辞書） | `dicdata_store_state::DicdataStoreState` |
| TypoCorrectionGenerator | 入力誤りの補正候補を確率の高い順に出す生成器（直接入力表とローマ字→かなの表を持つ） | `typo_correction::TypoCorrectionGenerator` |
| spell-out | 数を漢数字で書く規則（`一万`・`二億六千四百万九`）。Swift の `NumberFormatter` を、実測 17489 件に合わせた手書きの規則で置いた | `dictionary_management::spell_out` |
| golden の往復 | Swift と Rust が同じ操作列で同じバイト列を書き、互いに相手のファイルを読んで同じ状態になることの確認（`GoldenGen memory` / `memory-cross`） | `tests/dictionary_management_golden.rs` |
| Lattice | 変換のラティス。入力側（input）と表層側（surface）の 2 本の添字ごとに `LatticeNodeArray` を持つ。`prefix`・`suffix`・`merge` で前の結果を使い回す | `conversion_algorithms::Lattice` |
| LatticeDualIndexMap | `ComposingText` の input 添字と surface 添字を結び、ラティスを引く添字（`DualIndex`: input のみ・surface のみ・両方）の列を作る | `conversion_algorithms::LatticeDualIndexMap` |
| LatticeNode / LatticeNodeRef | ラティスのノード。元は `final class` でラティス・終端ノード・前回の結果の間で共有され、後から `range` や `values` が書き換わる。Rust は `Arc<Mutex<LatticeNode>>` の `LatticeNodeRef`（`lock()` は再入を検知して panic） | `conversion_algorithms::lattice_node` |
| RegisteredNode | ノードを前のノードの鎖につないだ経路の 1 点（元は `indirect enum`）。`Arc` で鎖を共有する。`constraintMatchedUTF8Count` は接頭辞制約の一致バイト数 | `conversion_algorithms::RegisteredNode` |
| CandidateData / ClauseDataUnit | 文節ごとの区切りを持つ変換結果と、その 1 文節（表記・範囲・mid・次の lcid）。`processClauseCandidate` で `Candidate` になる | `converter_api::{CandidateData, ClauseDataUnit}` |
| Kana2Kanji | 変換本体。`kana2lattice_all`（全文）・`_changed`（末尾の差し替え）・`_no_change`（そのまま）・`_after_complete`（文節確定後）・`_all_with_prefix_constraint`（接頭辞制約付き） | `conversion_algorithms::Kana2Kanji` |
| PrefixConstraint | 先頭の表記をバイト列で固定する制約（`hasEOS` で文末まで固定）。Zenzai 側の型で、Core が使う分だけ仮置きした | `conversion_algorithms::zenzai::PrefixConstraint` |
| PostCompositionPredictionCandidate | 確定後の予測変換の候補（`additional` は後ろに足す、`replacement` は確定済みの末尾を置き換える） | `conversion_algorithms::PostCompositionPredictionCandidate` |
| 同点グループ | 値（`f32` のビット）が完全に等しい候補の集まり。同点の並びは ADR-010 の既知の差なので、グループ内は順不同、グループ間は順序込みで Swift と比べる | `tests/conversion_algorithms_golden.rs` |
| NeuralRuntime | zenz を動かす層（モデル・context・トークン化・decode）。既定は空の実装、feature `zenzai` で llama.cpp（`llama-cpp-2`） | `zenz::neural_runtime::{NeuralRuntimeModel, NeuralRuntimeContext}`（llama.cpp 側は `zenz/llama_backend.rs`） |
| ZenzaiMemoizationCache | zenz の評価結果・先頭の変換結果・プロンプトのトークンを覚える LRU（NSCache の近似） | `zenz::zenz_context::ZenzaiMemoizationCache` |
| ZenzPromptBuilder | zenz へ渡すプロンプトを作る（`\u{EE00}` 入力・`\u{EE01}` 出力・`\u{EE08}` 位置合わせの区切り などのタグ） | `zenz::zenz_prompt_builder::ZenzPromptBuilder` |
| ZenzCandidateEvaluator | 候補を zenz で評価し、合格・修正が必要・全体の置き換え・誤りを返す | `zenz::zenz_candidate_evaluator::ZenzCandidateEvaluator` |
| ZenzaiTypoCandidateGenerator | 言語モデルのビーム探索で入力誤りの訂正候補を作る（zenz か n-gram） | `zenz::zenzai_typo_candidate_generator::ZenzaiTypoCandidateGenerator` |
| FixedSizeHeap / Heap | 上位 k 件だけを持つヒープ / swift-collections 1.7.7 の min-max ヒープ（Apache-2.0。同点は 1.2.0 以降の規則） | `zenz::FixedSizeHeap` / `zenz::Heap`（`HeapOrd`） |
| ConverterAPI | `KanaKanjiConverter`（変換の管理）・`Candidate`・`ConvertRequestOptions`・`AncoSession`・特殊変換・`TextReplacer` をまとめた層。`src/converter_api/`。元は参照型（`final class`）の `KanaKanjiConverter` は所有値にして、状態を変える関数は `&mut self` で受ける | `converter_api::KanaKanjiConverter` |
| ConversionSessionState | `KanaKanjiConverter` がセッションごとに持つ状態（前回の入力・ラティス・確定済みの候補・Zenzai のキャッシュ・予測のキャッシュ） | `converter_api::kana_kanji_converter` |
| SpecialCandidateProvider | 辞書に無い特殊な候補（日付・メール・Unicode・版・時刻・カンマ区切りの数）を作る部品 | `converter_api::special_conversion` |
| TemplateData / parseTemplate | 辞書の `<date ...>`・`<random ...>` のテンプレート語を、実行時の日時・乱数で展開する。`Date()` と乱数を引数で渡せる形にして照合した | `converter_api::template_data`・`candidate` |
| DateFormatter（自前） | ICU の日付パターンの自前実装（ja_JP・en_US、gregorian・japanese）。改暦前はユリウス暦、元号は `era_table.rs`（実測の 233 件） | `converter_api::date_format` |
| width_table | `applyingTransform(.fullwidthToHalfwidth)` を、U+0000–U+2FFFF の 1 文字ずつの実測で作った対応表（順 252 件・逆 224 件） | `converter_api::width_table` |

| api_variants | Swift 自身が実行ごとに結果を変えるケース（ADR-010）で、観測した全ての `main`・`prediction`。`converter_api_golden.rs` はそのどれかに一致すれば通す | `tests/golden/api_variants.json` |
| default-dictionary 資源バンドル | SwiftPM が作る `AzooKeyKanaKanjiConverter_KanaKanjiConverterModuleWithDefaultDictionary.bundle` フォルダー（`Dictionary/`・`EmojiDictionary/`）。Windows では実行ファイルのあるフォルダー直下から探す（`Bundle.module`。Swift 6.4.3 で実測、見つからないと `fatalError`）。Rust は `Err` を返す | `kana_kanji_converter_default_dictionary::ResourceBundle` |
| DefaultDictionaryError | 資源バンドルが見つからない（`ResourceBundleNotFound`、探した場所つき）・実行ファイルの場所を取れない（`ExecutablePathUnavailable`）。元の `fatalError` に当たる | `kana_kanji_converter_default_dictionary::DefaultDictionaryError` |
| `*_with_dictionary_directory` | 配布物の辞書の置き場所が決まるまでの入口。`withDefaultDictionary` の「バンドルから探す」を除き、辞書のフォルダー（絵文字は辞書のファイル）を引数で受け取る | `kana_kanji_converter_default_dictionary::default_dictionary` |
| ArgumentParser 最小実装 | swift-argument-parser の解析（`SplitArguments`・`LenientParser`・位置引数・組み込みフラグ・「Did you mean」）と、エラー・usage の整形。clap の自動文言とは違うので、元の実出力に合わせて手で移した | `anco_cli::argument_parser` |
| Environment（anco-cli） | anco の変換系コマンドが使う実行環境。辞書バンドルの場所を持ち、見つからなければエラーにする | `anco_cli::Environment` |
| Outcome::Fallback | 移していない形で、glue が元の `anco` を動かす合図（wave 4 の後は返さない） | `anco_cli::Outcome` |
| print_line | Swift の `print` の移し。Windows では CRT のテキストモードに合わせて `\n` を `\r\n` にして標準出力へ書く | `swift_utils::stdout::print_line` |
| Node（anco-cli） | anco のコマンド木（Root・Help・Run・Session・Evaluate・ZenzEvaluate・Dict・DictRead・DictBuild・NGram・NGramTrain・NGramInference）。引数を子の名前で下り、help・ダンプ・補完・既定サブコマンドを決める | `anco_cli::anco::Node` |
| Outcome::Crash | 元が停止（`fatalError`・範囲外参照）する形。標準出力を出さず、stderr に1行、終了コードは元と同じ `-1073741795`（0xC000001D） | `anco_cli::Outcome::Crash` |
| swift_sort | Swift の `sorted(by:)`（安定ソート `_stableSortImpl`）の逐語の移し。狭義弱順序でない比較子でも元と同じ並びになる | `anco_cli::swift_sort::sort_by` |
| translate_pattern | Swift `Regex` の構文（`\Q..\E`・`\X`・POSIX クラス）を `fancy-regex` の構文へ直す。後方先読みは元と同じくエラー | `anco_cli::dict_read_command` |
| dict_chars（CHARS） | `BuildCommand.swift` の `char2UInt8`（LOUDS の文字 ID の並び、234 文字） | `anco_cli::dict_chars::CHARS` |
| Unsupported（trainer） | Windows の元で `trainNGramFromFile` が `fatalError` で止まることを表すエラー | `efficient_ngram::Unsupported` |
