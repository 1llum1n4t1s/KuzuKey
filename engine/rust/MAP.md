# 移植マップ

**目的:** AzooKeyKanaKanjiConverter `6da8174`（`engine/`）を純 Rust のエンジンにし、Kuzukey のサーバーから使う。

**決定:** [DECISIONS.md](DECISIONS.md)（ADR-001〜029）。用語は [GLOSSARY.md](GLOSSARY.md)。調査は [research/](research/)。

## 単位と状態

状態: `open` / `claimed by <session> <date>` / `done`。wave の順に進める（ADR-008）。

| wave | 単位 | 行 | 状態 | 備考 |
| ---: | --- | ---: | --- | --- |
| 0 | `Sources/KanaKanjiConverterModule/DictionaryManagement/Entry/` | 155 | done | `crates/kana-kanji-converter` の `dictionary_management::entry`。`PValue` は f32（Windows） |
| 0 | `Sources/KanaKanjiConverterModule/InputManagement/InputTables/` | 1189 | done | `crates/kana-kanji-converter` の `input_management::input_tables`。表の中身は元の順序のまま。`InputPiece` などの最小の型を同モジュールに置いた（wave 1 で `InputManagement/` へ移す） |
| 0 | `Sources/SwiftUtils/` | 528 | done | `crates/swift-utils` |
| 0 | `Sources/EfficientNGram/`（推論のみ） | 788 | done | `crates/efficient-ngram`。Windows の元と同じダミー（ADR-011）。トークナイザは `tokenizers` crate を使わず自前（理由は下の「wave 0 で Swift に合わせた挙動」） |
| 1 | `Sources/KanaKanjiConverterModule/ConverterAPI/Replacer/` | 126 | done | ConverterAPI と同じ |
| 1 | `Sources/KanaKanjiConverterModule/ConversionAlgorithms/Zenzai/` | 611 | done | Swift テスト 26 件（モデル不要分）＋Heap golden。既定は Windows と同じ空の runtime、llama.cpp は feature `zenzai`。モデル要の 15 件は未移植 |
| 1 | `Sources/KanaKanjiConverterModule/ConversionAlgorithms/Core/` | 807 | done | 同上 | |
| 1 | `Sources/KanaKanjiConverterModule/ConverterAPI/SpecialConversion/` | 714 | done | ConverterAPI と同じ |
| 1 | `Sources/KanaKanjiConverterModule/ConverterAPI/Session/` | 996 | done | ConverterAPI と同じ |
| 1 | `Sources/KanaKanjiConverterModule/ConversionAlgorithms/` | 765 | done | Swift テスト 5 件＋実辞書 golden 579 入力 | |
| 1 | `Sources/KanaKanjiConverterModule/InputManagement/` | 906 | done | Swift テスト 46 件を移して通過。 書き込み先 `crates/kana-kanji-converter/src/input_management/`・`tests/input_management_*.rs` |
| 1 | `Sources/KanaKanjiConverterModule/DictionaryManagement/DataStructure/` | 723 | done | Swift テスト 23 件＋往復 golden で通過。 書き込み先 `crates/kana-kanji-converter/src/dictionary_management/data_structure/`・`tests/data_structure_*.rs` |
| 1 | `Sources/KanaKanjiConverterModule/ConversionAlgorithms/Zenzai/Zenz/` | 2971 | done | Swift テスト 26 件（モデル不要分）＋Heap golden。既定は Windows と同じ空の runtime、llama.cpp は feature `zenzai`。モデル要の 15 件は未移植 |
| 1 | `Sources/KanaKanjiConverterModule/ConverterAPI/` | 1834 | done | Swift テスト 73 件＋実辞書 API golden 1005 件（揺れる 11 件は ADR-010 で known-ties.md）。保存処理は独立審査の指摘4件を修正 |
| 1 | `Sources/KanaKanjiConverterModule/DictionaryManagement/` | 2557 | done | Swift テスト 26 件＋保存形式の往復 golden 41 シナリオ。独立審査の指摘3件（低）を修正（tests/dictionary_management_review_fixes.rs） |
| 4 | `Sources/CliTool/Subcommands/NGramCommands/` | 97 | done | `crates/anco-cli` の `ngram_command.rs`。Windows の元は train が停止、inference が "[Error] Unsupported" を出すだけ（ADR-011）。それを再現した（ADR-025） |
| 2 | `Sources/KanaKanjiConverterModuleWithDefaultDictionary/` | 73 | done | ADR-013 のとおり別 crate `crates/kana-kanji-converter-default-dictionary`（`default_dictionary.rs`・`resource_bundle.rs`）。Swift の拡張メソッドは自由関数。資源バンドルが無いとき元は `fatalError`、Rust は `Result`。辞書のフォルダー・絵文字のファイルを引数で受ける形も公開。`Bundle.module` の解決は Windows で実測（下の「Bundle.module の解決」）。移す Swift テストは無し（下） |
| 3 | `Sources/CliTool/` | 23 | done | `crates/anco-cli`（`anco.rs`・`argument_parser.rs`）。`rust/app` の `main.rs` が直接呼ぶ（lift 済み。ADR-027）。replay 577/577、fallback 0% |
| 3 | `Sources/CliTool/Subcommands/` | 658 | done | 変換系（run・session・evaluate・zenz_evaluate・共有オプション）は wave 3、`dict`・`ngram`・`help`・補完スクリプト・`--experimental-dump-help` は wave 4 で移した（ADR-021、ADR-024、ADR-025） |
| 4 | `Sources/CliTool/Subcommands/DictCommands/` | 327 | done | `crates/anco-cli` の `dict_build_command.rs`・`dict_read_command.rs`・`dict_chars.rs`・`swift_sort.rs`。`rust/app` の `main.rs` が直接呼ぶ（lift 済み。ADR-027）。replay 724/724 一致、fallback 0%（ADR-025） |

## 未決の問い

- 対象プラットフォーム（Windows x64 のみか、arm64 も含むか）。

## 決まったこと（wave 1 の開始時）

- Zenzai は Zenzai なしのケースだけ厳密一致（ADR-017）。
- Unicode の既知の差2つは受け入れ（ADR-016）。
- rsmarisa と C++ marisa の互換実験を wave 1 の間に行う（ADR-015）。
- swift-collections は 1.7.7（`engine/Package.resolved`）。Heap の同点規則は 1.2.0 以降のもの（research/HeapModule.md 2章）。
- 元の anco は Zenzai のトレイトなしでビルドされ、`NeuralRuntime` は `#if (Zenzai || ZenzaiCPU) && AZKZenzFramework` の外の空の実装になる。Rust でも llama.cpp の部分は cargo の feature の後ろに置く。

## 範囲外

- なし。`EfficientNGram` の Trainer、`anco dict`・`ngram` は ADR-024 で範囲に戻し、wave 4 で移した。ただし Windows の元は Trainer を持たないので、移したのは元の Windows ビルドの挙動（停止・"[Error] Unsupported"）だけ。本物の Trainer・推論は足していない（ADR-011、足すなら別の変更で本人の了承が要る）。

## 下準備の状態

- [x] Swift for Windows の導入（ADR-004）。Swift 6.4.3。ビルドは VS Build Tools 2026 の開発環境・`SDKROOT`・`core.symlinks=false` が要る
- [x] 辞書サブモジュールの取得と `anco` のビルド（`.build/out/Products/Release-windows-x86_64/CliTool.exe`、Zenzai なし）
- [x] `app record`（ADR-003・007）: 577 ケース（入力 273 は `app-inputs.jsonl`、罠 300、例 4）

## 記録で分かった元の揺れ

- 同点の候補の順序が実行ごとに変わる（例: `run こんにちは` の1位）。`--report_score` で `こんにちはー`・`こんにちはあ`・`こんにちはぁ` が同じ -4.7947006 で、`SWIFT_DETERMINISTIC_HASHING=1` で順序が変わることを確かめた。Swift の Dictionary/Set の順序がハッシュの乱数で変わるため。記録の2回で揺れが出なかったケースは、replay で別の順序になり失敗することがある（front-door の初回 replay で `run-typo-off-6`・`trap-072-run`・`trap-073-run`）。上位 N 件で切ると、どの候補が入るかも変わる。ADR-010 で既知の差として受け入れ、揺れる15件は [app-cases/known-ties.md](app-cases/known-ties.md) のとおり記録を手で直した（digest の追跡から外れる。緩めた確認）。
- 揺れは作業フォルダーや環境変数の長さで変わり、同じ条件で繰り返すと揺れない。洗い出しは条件を変えて13回ずつ動かした。
- `session` の経過時間と一時フォルダーのパスは `--normalize`（`elapsed`・`tmpdir`）で正規化した。
- lift 済み（ADR-027）: `rust/app` は元に落とさない純 Rust。release ビルドの replay は 724/724 一致、fallback 0%。

## 実行環境の注意

- 元の anco と front-door を動かすには、Swift の `Runtimes\6.4.3\usr\bin` が PATH に要る（ユーザーの PATH に入っている）。無いと終了コード 53 で何も出さずに終わる。
- `session` は処理時間と作業フォルダーのパスを出すので、その部分はワイルドカード。

## 記録されていない公開関数

`obligations --check` の6件（EfficientNGram の `generateText`・Trainer の3関数、SwiftUtils の `debug`・`withMutableValue`）は、本人の判断（ADR-014）で除外した（ADR-018・ADR-019）。残る blocker は family の attest 6件（lift の前に本人が判断する）。

## テスト対応表（wave 0）

Swift のテスト名 → Rust のテスト名。期待値は元のまま。Rust のテストは各 crate の `tests/` にある。

### SwiftUtils → `crates/swift-utils/tests/swift_utils_tests.rs`（24 件、全部移した）

| Swift（クラス.テスト） | Rust（モジュール::関数） |
| --- | --- |
| CharacterUtilsTests.testIsKogana / testIsDakuten / testIsHandakuten / testKogaki / testOgaki | character_utils_tests::test_is_kogana / test_is_dakuten / test_is_handakuten / test_kogaki / test_ogaki |
| CharacterUtilsTests.testDakuten / testMudakuten / testHandakuten / testMuhandakuten | character_utils_tests::test_dakuten / test_mudakuten / test_handakuten / test_muhandakuten |
| CharacterUtilsTests.testToHiragana / testToKatakana / testRequestChange | character_utils_tests::test_to_hiragana / test_to_katakana / test_request_change |
| StringExtensionTests.testToKatakana / testToHiragana | string_extension_tests::test_to_katakana / test_to_hiragana |
| StringTests（StringUtilsTests.swift）.testEnglishDictionaryWordsAndPrefixes | string_tests::test_english_dictionary_words_and_prefixes |
| StringTests.testIsKana / testOnlyRomanAlphabetOrNumber / testOnlyRomanAlphabet / testContainsRomanAlphabet / testIsEnglishSentence | string_tests::test_is_kana / test_only_roman_alphabet_or_number / test_only_roman_alphabet / test_contains_roman_alphabet / test_is_english_sentence |
| StringTests.testToKatakana / testToHiragana | string_tests::test_to_katakana / test_to_hiragana |
| StringTests.testPerformanceExample | string_tests::test_performance_example（Swift は `measure` だけで検証なし。Rust は空のテスト） |
| WithMutableValueTests.testWithMutableValue | with_mutable_value_tests::test_with_mutable_value |

### EfficientNGramTests → `crates/efficient-ngram/tests/efficient_ngram_tests.rs`（3 件）

元は `#if canImport(SwiftyMarisa)` の中で、Windows では実行されない（0 件）。トークナイザだけで足りる 3 件を Rust で実行する。

| Swift（SwiftNGramTests） | Rust |
| --- | --- |
| testTokenizers | test_tokenizers |
| testTokenizerDecodedVocabBoundaryProbe | test_tokenizer_decoded_vocab_boundary_probe |
| testFastTokenizerPathMatchesSlowForRepresentativeInputs | test_fast_tokenizer_path_matches_slow_for_representative_inputs |

Trainer 系のテスト（testTrain\*、プロファイル用など）は範囲外（ADR-005）。marisa が要るテストは移さない（ADR-011）。

### Swift 実機で採取した照合データ（`tests/golden/`）

Swift のテストに無い挙動は、Swift 6.4.3 で実行して採取した値と照合する。

- `swift-utils/tests/golden/swift_utils.json` → `swift_golden.rs`（文字列判定・変換、Character の判定・変換、Float/Double の description）
- `efficient-ngram/tests/golden/tokenizer.json` → `swift_golden.rs`（82 入力の encode（高速・全文）、35420 件の decode、全 6000 ID の decode、全 Unicode スカラーのスカラー毎 encode のハッシュ）
- `efficient-ngram/tests/golden/slow_extra.json` → 全文 encode の 215 入力（空白類・アポストロフィ・数字・結合文字・added token・added token の区切り位置のずれ）
- `swift-utils/tests/golden/unicode.json` → `swift_unicode.rs`（全スカラーの大小判定・変換、ICU の文字クラス、置換を止める集合、NFC・NFD、書記素 1 スカラーの挙動）
- `swift-utils/tests/golden/segmentation.json` → 同上（書記素分割 19,857 列、NFC・NFD の代表列 19,894 件）
- `swift-utils/tests/golden/replace.json` → `swift_golden.rs::replacing_occurrences_matches_swift`（12,005 件）
- `kana-kanji-converter/tests/wave0_tests.rs::tables_match_swift_source_entry_by_entry`: 4 つの入力表を、元の Swift ソースの `"key": "value",` 行と全件・同じ順序で突き合わせる（ROMAN 292・AZIK 611・JIS 121・US 118）

### InputManagement → `crates/kana-kanji-converter/tests/input_management_*.rs`（46 件、全部移した）

期待値は元のまま。Swift の `Dictionary` リテラルは、書いた順のペアの列で渡す。`custom.tsv` などの一時ファイルは、並列実行で競合しないよう Rust ではテストごとに別名にした。

| Swift（クラス.テスト） | Rust（ファイル::関数） |
| --- | --- |
| ComposingTextTests.testIsEmpty / testInsertAtCursorPosition / testMovingCursorAndInsert / testDeleteForward / testMovingCursorAndDeleteForward / testDifferenceSuffix / testIndexMap | input_management_composing_text::test_is_empty / test_insert_at_cursor_position / test_moving_cursor_and_insert / test_delete_forward / test_moving_cursor_and_delete_forward / test_difference_suffix / test_index_map |
| ComposingTextTests.testNEndOfTextConversion / testNEndOfTextComposition / testEndOfTextDeletion / testPrefixCompleteWithNInput / testPrefixCompleteWithAZIK | input_management_composing_text::test_n_end_of_text_conversion / test_n_end_of_text_composition / test_end_of_text_deletion / test_prefix_complete_with_n_input / test_prefix_complete_with_azik |
| InputStyleManagerTests.testCustomTableLoading / testCustomTableLoadingWithBlankLines / testCustomTableLoadingWithCommentLines / testCustomTableLoadingWithSpecialTokens / testTableRegisteration | input_management_input_style_manager::test_custom_table_loading / test_custom_table_loading_with_blank_lines / test_custom_table_loading_with_comment_lines / test_custom_table_loading_with_special_tokens / test_table_registeration |
| InputTableExportTests.testExportTable_EncodesCharactersAndTokens / testExportTable_EncodesShiftKeys / testExportTable_ThrowsOnUnsupportedKey / testKeepingOriginalOrder / testDefaultTableExport | input_management_input_table_export::test_export_table_encodes_characters_and_tokens / test_export_table_encodes_shift_keys / test_export_table_throws_on_unsupported_key / test_keeping_original_order / test_default_table_export |
| InputTableFormatTests.testFullyValid / testInvalidTabCount / testUnknownBraceTokenKey / testUnknownBraceTokenValue / testUnclosedBrace / testShiftNotAtTail / testLineNumberWithFormerComment / testDuplicateDifferentValue / testDuplicateSameValue | input_management_input_table_format::test_fully_valid / test_invalid_tab_count / test_unknown_brace_token_key / test_unknown_brace_token_value / test_unclosed_brace / test_shift_not_at_tail / test_line_number_with_former_comment / test_duplicate_different_value / test_duplicate_same_value |
| Roman2KanaTests（InputTablesTests.swift）.testToHiragana / testAny1Cases / testKanaJIS / testKanaUS / testDesktopRomanToKana / testAZIKCompatibility / testTableMerge | input_management_input_tables::test_to_hiragana / test_any1_cases / test_kana_jis / test_kana_us / test_desktop_roman_to_kana / test_azik_compatibility / test_table_merge |
| KeyInputTests.testKeySpecificRuleBeatsCharacterRule / testKeyRuleOnly / testCharacterRuleOnly / testShiftUnderscorePriority / testAnyCharacterCapturesKeyIntention / testKeyAtTailMatches / testKeyAtTailPriorityOverCharacter / testComposingTextWithKey | input_management_key_input::test_key_specific_rule_beats_character_rule / test_key_rule_only / test_character_rule_only / test_shift_underscore_priority / test_any_character_captures_key_intention / test_key_at_tail_matches / test_key_at_tail_priority_over_character / test_composing_text_with_key |

### Entry・InputTables に当たる Swift テスト → wave 1 で移す

Entry と InputTables だけで完結する Swift テストは無い。次は、wave 1 の型（`ComposingText`・`InputStyleManager`・`InputTable.applied`・`DicdataStore`・`Lattice` など）が要るので移していない。wave 1 で移す。

- InputManagement/InputTablesTests.swift（クラス `Roman2KanaTests`: testToHiragana・testAny1Cases・testKanaJIS・testKanaUS・testDesktopRomanToKana・testAZIKCompatibility・testTableMerge、7 件。表は `InputTable.applied` 経由で使う）
- InputManagement/InputTableExportTests.swift・InputStyleManagerTests.swift・KeyInputTests.swift・ComposingTextTests.swift
- ConversionAlgorithms/LatticeTests.swift・RegisteredNodeTests.swift・ZenzPromptBuilderTests.swift
- ConverterAPI/CandidateTests.swift・ConverterTests.swift・EnglishDictionaryTests.swift・PredictiveInputCacheTests.swift・TemplateConversionTests.swift
- DictionaryManagement/DicdataStoreTests.swift・DictionaryBuilderTests.swift・LearningMemoryTests.swift・LOUDSTests.swift・TemporalLearningMemoryTrieTests.swift
- KanaKanjiConverterModuleWithDefaultDictionaryTests/（ConverterTests.swift・ZenzaiTests.swift・DicdataStoreTests.swift）→ 移し終えた（`#if Zenzai` の15件を除く。「ConverterAPI」「DictionaryManagement」の節と、wave 2 の節）

Entry と InputTables の Rust の確認は、Swift のソースから読み取った挙動の単体テスト（`crates/kana-kanji-converter/tests/wave0_tests.rs`、15 件）で行う。表の件数（292・611・121・118）と additionalMapping の並びを含む。

### DataStructure → `crates/kana-kanji-converter/tests/data_structure_*_tests.rs`（Swift 23 件 → Rust 23 件、全部通る）

Swift のソース → Rust: `DataStructure/LOUDS.swift` → `src/dictionary_management/data_structure/louds.rs`（`Louds`・`MovingTowardPrefixSearchHelper`）、`extension LOUDS.swift` → `loading.rs`（`Louds` の読み込み・`parse_binary`・`parse_loudstxt3_binary`）、`DictionaryBuilder.swift` → `dictionary_builder.rs`（`DictionaryBuilder`・`Loudstxt3Builder`・`Row`）。期待値は元のまま。辞書は `Tests/KanaKanjiConverterModuleTests/DictionaryMock` を直接読む。

| Swift（クラス.テスト） | Rust（ファイル::モジュール::関数） |
| --- | --- |
| LOUDSTests.testSearchNodeIndex | `data_structure_louds_tests.rs`::louds_tests::test_search_node_index |
| LOUDSParsingTests.testValidFieldsAndTrailingOmittedWordInDataSlice / testTruncatedNumericRowsAreRejected / testFieldCountMismatchRejectsWholeRubyGroup / testInvalidUTF8RejectsWholeRubyGroup / testValidUTF8BytesArePreserved / testMalformedEntryDoesNotDiscardOtherEntries / testInvalidHeadersAndOffsetsAreRejected | `data_structure_louds_parsing_tests.rs`::louds_parsing_tests::test_valid_fields_and_trailing_omitted_word_in_data_slice / test_truncated_numeric_rows_are_rejected / test_field_count_mismatch_rejects_whole_ruby_group / test_invalid_utf8_rejects_whole_ruby_group / test_valid_utf8_bytes_are_preserved / test_malformed_entry_does_not_discard_other_entries / test_invalid_headers_and_offsets_are_rejected |
| DictionaryBuilderTests.testExportAndLoadUserDictionary_RoundTrip / testExportShardByFirstChar_RoundTrip / testLoudstxt3BuilderBinaryParseConsistency / testLoudstxt3WritersOmitTabRowsWithoutMovingSlots / testExportOmitsTabsInRubyAndWord / testWordOmissionExactMatchOnly / testEscapedIdentifierFilenames / testAligned2048EmptySlotsAreParsable / testExportWithCustomShardShiftWritesAlignedFiles | `data_structure_dictionary_builder_tests.rs`::dictionary_builder_tests::test_export_and_load_user_dictionary_round_trip / test_export_shard_by_first_char_round_trip / test_loudstxt3_builder_binary_parse_consistency / test_loudstxt3_writers_omit_tab_rows_without_moving_slots / test_export_omits_tabs_in_ruby_and_word / test_word_omission_exact_match_only / test_escaped_identifier_filenames / test_aligned2048_empty_slots_are_parsable / test_export_with_custom_shard_shift_writes_aligned_files |
| DictionaryBuilderTests.testEscapedIdentifierAsciiLetters / AsciiSymbolsAndSpace / HiraganaKatakanaKanji / MultiScalarEmojiFlag / ReservedIdentifiersRemainUnchanged / EmptyString | 同 `dictionary_builder_tests`::test_escaped_identifier_ascii_letters / _ascii_symbols_and_space / _hiragana_katakana_kanji / _multi_scalar_emoji_flag / _reserved_identifiers_remain_unchanged / _empty_string |

- `testEscapedIdentifierFilenames` の最後の `DicdataStore.loadLOUDS(query:state:)` は、DictionaryManagement の移植で足した。
- 他の単位が要って移せないテストは無い（DicdataStoreTests・LearningMemoryTests・TemporalLearningMemoryTrieTests・JapaneseNumberConversionTests は別の単位）。

照合（`tests/data_structure_golden.rs` と `tests/golden/dictionary.json`、Swift 6.4.3 の実測）:

- 合成した入力 20 ケース（既定の分割・先頭の文字ごとの分割・分割の幅 3/4・非 BMP・正規等価・タブ・値の端・空・LOUDS のビット数の境目）を DictionaryBuilder に通した全ファイルが、Swift と**バイト単位で同一**（全ファイルの名前・サイズ・FNV-1a 64、小さいファイルは中身も）。
- 実辞書（`azooKey_dictionary_storage/Dictionary`）の `[0021]`・`[3042]`・`[30B7]` の loudstxt3 を全部読み戻して作り直したファイルが、Swift と同一（実辞書の同名ファイルとの一致数も同じ）。
- 実辞書の全識別子 221 個について、Swift の LOUDS 読み込みの結果とハッシュが一致: 全ノードの `childNodeIndices`、loudstxt3 の全項目の解析、全 ruby の `searchNodeIndex`（loudstxt3 の位置と食い違い 0 件）、存在しない列の検索、`prefixNodeIndices`（深さ・件数違いと `charOptions`）、`MovingTowardPrefixSearchHelper` の連続更新。代表の 83 件は ruby と値を JSON に直接持つ。
- 元の `String.contains("\t")` は Foundation の一致規則（タブの直後に結合文字が続くと見つからない）。Rust は `swift_utils::replacing_occurrences` と同じ規則で判定する（`graphemes`・`containsTab` の実測 17 件で確認）。

### DictionaryManagement 直下 → `crates/kana-kanji-converter/tests/dictionary_management_*.rs`（Swift 26 件 → Rust 26 件、全部通る）

Swift のソース → Rust（`src/dictionary_management/`）: `DicdataStore.swift` → `dicdata_store.rs`（表は `dicdata_tables.rs`・`numeric_table.rs`・`spell_out.rs`）、`DicdataStoreState.swift` → `dicdata_store_state.rs`、`LearningMemory.swift` → `learning_memory.rs`、`LearningType.swift` → `learning_type.rs`、`TypoCorrection.swift` → `typo_correction.rs`、`JapaneseNumber.swift` → `japanese_number.rs`。DicdataStore が要る他単位の最小の型は仮置き（`converter_api/` の `Candidate`・`KeyboardLanguage`、`conversion_algorithms/` の `LatticeNode`・`RegisteredNode`・`PostCompositionPredictionCandidate` など。該当の単位を移すときに置き換える）。

| Swift（クラス.テスト） | Rust（ファイル::関数） |
| --- | --- |
| DicdataStoreTests.testExportUserDictionaryAndReadViaDicdataStore | `dictionary_management_dicdata_store_tests.rs`::test_export_user_dictionary_and_read_via_dicdata_store |
| LearningMemoryTests.testTabsAreNotLearnedAsWordsOrCombinedEntries / testSaveKeepsLaterShardsWhenEarlierShardIsMissing / testSaveDiscardsCorruptStoredEntries / testSaveSkipsWhenNoPendingMemory / testPauseFileIsClearedOnInit / testMemoryFilesCreateAndRemove / testForgetMemory / testCoarseForgetMemory | `dictionary_management_learning_memory_tests.rs`::test_tabs_are_not_learned_as_words_or_combined_entries / test_save_keeps_later_shards_when_earlier_shard_is_missing / test_save_discards_corrupt_stored_entries / test_save_skips_when_no_pending_memory / test_pause_file_is_cleared_on_init / test_memory_files_create_and_remove / test_forget_memory / test_coarse_forget_memory |
| TemporalLearningMemoryTrieTests（5 件） | `dictionary_management_temporal_learning_memory_trie_tests.rs`::test_memorize_rejects_unrepresentable_text / test_memorize_and_match / test_memorize_twice / test_memorize_update_count_and_forget / test_coarse_forget |
| JapaneseNumberConversionTests.testJapaneseNumberConversion | `dictionary_management_japanese_number_conversion_tests.rs`::test_japanese_number_conversion |
| DicdataStoreTests（DefaultDictionary 側、11 件: testMustWords / testMustNotWords / testMustCorrectTypo / testMustCorrectTypoRoman2Kana / testLookupDicdata / testWiseDicdata / testDynamicUserDict / testDynamicUserShortcuts / testDynamicUserDictWithConversion / testDynamicUserDictWordLongerThanDictionaryPrefixes / testPossibleNexts） | `dictionary_management_default_dictionary_dicdata_store_tests.rs`::test_must_words ... test_possible_nexts（同名の snake_case）。標準辞書 `azooKey_dictionary_storage/Dictionary` を直接読む。元の 11 件は全部 DicdataStore だけで動くので全部移した |
| DictionaryBuilderTests.testEscapedIdentifierFilenames の最後の `loadLOUDS` | `data_structure_dictionary_builder_tests.rs`::dictionary_builder_tests::test_escaped_identifier_filenames に追加（上の DataStructure の注記は、これで解消） |

往復 golden（`tests/dictionary_management_golden.rs`、`tests/golden/memory.json`・`dicdata.json`、Swift 6.4.3 の実測）:

- `memory.json`: LearningMemory・ユーザー辞書・一時学習の操作列 41 シナリオ（時計は固定）。各ステップ後の全ファイル（`memory.louds`・`.loudschars2`・`.memorymetadata`・`memory{N}.loudstxt3`・`.pause`・`.2` の一時ファイル）が Swift と**バイト単位で同一**。破損・途中書き・空のファイルの読み込みと、置換（`.2`→`.pause`→本体→削除）・`reset` の順序も元のとおり。
- 双方向: Rust が Swift の書いたファイルを読んで同じ状態になる（`memory_golden_rust_reads_files_written_by_swift`）。Swift が Rust の書いたファイルを読む向きは `GoldenGen memory-cross`（Rust が書き直した各シナリオの途中ファイルを Swift に読ませ、41/41 が golden の続きと一致）。
- `dicdata.json`: spell-out（漢数字、17489 件、|n| 9e12 まで）、静的表（wordTypes・penaltyRatio・predictionUsable・needWValueMemory・includeMM・isClause）、全角→半角表、JapaneseNumber（26548 件）、`Character.isNumber` の範囲表（235 範囲）。

元の不具合として残したもの: 温度記憶が `penalty.isZero` のとき二重に入る、`penaltizedElementIfFeasible` が補正前の要素を返す、`loadLOUDS`/`getDicdataFromLoudstxt3` が user・user_shortcuts・memory の失敗後に標準辞書の同名を引く、`preloadDictionary` が `importedLoudses` を更新しない、`availableMaxIndex` がノード番号、`getZeroHintPredictionDicdata` の `\r\n` 非分割。Dictionary/Set の列挙順が出力に出る所は `indexmap` の出現順にした（ADR-010）。

### ConversionAlgorithms → `crates/kana-kanji-converter/tests/conversion_algorithms_*.rs`（Swift 5 件 → Rust 5 件、全部通る＋実辞書の golden）

Swift のソース → Rust（`src/conversion_algorithms/`）: `Lattice.swift` → `lattice.rs`、`LatticeNode.swift` → `lattice_node.rs`、`RegisteredNode.swift` → `registered_node.rs`、`Kana2Kanji.swift` → `kana2kanji.rs`、`Prediction.swift` → `prediction.rs`、`PostCompositionPredictionCandidate.swift` → `post_composition_prediction_candidate.rs`、`Core/FullInputProcessing.swift` → `core/full_input.rs`、`Core/FullInputProcessingWithPrefixConstraint.swift` → `core/full_input_with_prefix_constraint.rs`、`Core/PredictionProcessing.swift` → `core/prediction_processing.rs`、`Core/PrefixCompletionProcessing.swift` → `core/prefix_completion.rs`、`Core/SuffixReplacementProcessing.swift` → `core/suffix_replacement.rs`、`Core/UnchangedInputProcessing.swift` → `core/unchanged_input.rs`。仮置きを本物に置き換えたもの: `Candidate`・`CandidateData`・`ClauseDataUnit`（`converter_api/candidate.rs`）、`LatticeNode`・`RegisteredNode`・`LatticeIndex`・`LatticeRange`・`PredictionType`・`PostCompositionPredictionCandidate`。新しい仮置き: `zenzai::PrefixConstraint`（Zenzai 側の型。Core が使う分だけ）、`ZenzaiVersionDependentMode`（`converter_api/convert_request_options.rs`）。

| Swift（クラス.テスト） | Rust（ファイル::関数） |
| --- | --- |
| LatticeTests.testDualIndexMap | `conversion_algorithms_lattice_tests.rs`::test_dual_index_map |
| RegisteredNodeTests.testBOSNode / testFromLastCandidate / testGetCandidateData | `conversion_algorithms_registered_node_tests.rs`::test_bos_node / test_from_last_candidate / test_get_candidate_data |
| ClauseDataUnitTests.testMerge | `conversion_algorithms_clause_data_unit_tests.rs`::test_merge |

`swift-test-baseline.md` で Windows の Swift が通る 5 件を全部移した（期待値は元のまま。範囲外の添字は `get(i)` で確かめる）。ZenzPromptBuilderTests・ZenzaiTypoIncrementalTests・FixedSizeHeapTests は Zenzai 側なので対象外。

テストの少ない変換本体は実辞書で golden 照合（`tests/conversion_algorithms_golden.rs`、`tests/golden/conversion_inputs.json`・`conversion_algorithms.json`、Swift 6.4.3 の実測。作り方は `tools/swift-golden/converter/README.md`）:

- 入力 579 件（ひらがな・ローマ字・数字・記号・全角・長文・`app-inputs.jsonl` の `run` 系入力）。入力ごとに、全文変換（誤り補正あり・なし）、1 文字ずつの入力（`kana2lattice_changed`、各ステップ）、`kana2lattice_no_change`、接頭辞制約（N_best 10・1、`hasEOS`）、`buildLatticeWithIncrementalCache`、変換中の予測変換、確定後の予測変換・ゼロヒント予測、文節確定後（`kana2lattice_afterComplete`）の結果を、候補の文字列・値（`f32` のビット）・ruby・各要素の lcid/rcid/mid・順序で比べる。ラティスのノードは件数とハッシュ。
- 同点（値のビットが完全に等しい）は、グループ内を順不同、グループ間を順序込みで比べる。N_best（確定後予測 15・ゼロヒント 10・変換中の予測 5）や先頭 8 件の切れ目にかかる最後のグループだけは、値と件数だけ比べる（どの同点が残るかは Swift 自身が実行ごとに変わる）。
- 候補の一覧は全件だと 1 GB 近くになるので、件数・値の列のハッシュ・値の降順の先頭 8 件（1 文字ずつの各ステップは 3 件）だけ詳しく残す（`conversion_algorithms.json` は 12 MB）。8 件より後ろは値の列までを照合し、文字列・ruby・lcid/rcid/mid は見ていない。
- Swift を環境変数の長さを変えて 2 回動かし、Rust はどちらの golden とも一致した。Swift 同士で揺れたのは確定後予測（`post`）と変換中の予測（`predict`）の N_best の切れ目の同点だけ（579 入力中 21 入力: こんにちは・ねこ・abc・konnnichiha・こうぼうにもふでのあやまり・100えん・ゐゑ・あ　い・いろはにほへとちりぬるを・kudamono・neko・nezumi・kyuu・toki・kaishi・moushi・fu・gwa・world・Hello World・kn）。

### Zenzai → `crates/kana-kanji-converter/tests/zenzai_*.rs`（Swift 41 件のうち 26 件を移した。モデルなどが要る 15 件は未移植。`KanaKanjiConverter` が要る 2 件は ConverterAPI の節の `converter_api_zenzai_memoization_cache_tests.rs` に移した）

Swift のソース → Rust（`src/conversion_algorithms/zenzai/`）: `Zenzai/zenzai.swift`（`extension Kana2Kanji` と `ZenzaiCache`）→ `all_zenzai.rs`、`Zenz/Zenz.swift` → `zenz/zenz.rs`、`Zenz/ZenzContext.swift` → `zenz/zenz_context.rs`、`Zenz/ZenzCandidateEvaluator.swift` → `zenz/zenz_candidate_evaluator.rs`、`Zenz/ZenzaiTypoCandidateGenerator.swift` → `zenz/zenzai_typo_candidate_generator.rs`、`Zenz/ZenzPromptBuilder.swift` → `zenz/zenz_prompt_builder.rs`、`Zenz/ZenzInputTextGenerator.swift` → `zenz/zenz_input_text_generator.rs`、`Zenz/ZenzPureGreedyDecoder.swift` → `zenz/zenz_pure_greedy_decoder.rs`、`Zenz/ZenzCompatibleInputLanguageModelContext.swift` → `zenz/zenz_compatible_input_language_model_context.rs`、`Zenz/FixedSizeHeap.swift` → `zenz/fixed_size_heap.rs`、`Zenz/NeuralRuntime.swift` → `zenz/neural_runtime.rs`（feature `zenzai` のときの llama.cpp 呼び出しは `zenz/llama_backend.rs`）。swift-collections 1.7.7 の `Heap`（Apache-2.0）の手移植は `zenz/heap.rs`。

既定のビルドは元の Windows ビルド（Zenzai のトレイトなし）と同じで、`NeuralRuntime` は空の実装（モデルを読めず `couldNotLoadModel`）。llama.cpp で動かすのは feature `zenzai`（CPU 固定は `zenzai-cpu`）。

| Swift（クラス.テスト） | Rust（ファイル::関数） |
| --- | --- |
| ZenzPromptBuilderTests（22 件） | `zenzai_prompt_builder_tests.rs`::同名の snake_case（20 件）と、`converter_api_zenzai_memoization_cache_tests.rs`（`testZenzaiMemoizationCacheSurvivesStopComposition`・`testZenzaiMemoizationCacheIsScopedToConverterAndCanBePurged` の 2 件。移植済み） |
| ZenzaiTypoIncrementalTests.testIncrementalCheckpointMatchesFullSearchExactly | `zenzai_typo_incremental_tests.rs`::test_incremental_checkpoint_matches_full_search_exactly |
| FixedSizeHeapTests.testInsertIfPossibleKeepsTopKElements / testInsertIfPossibleReturnValueWhenFull | `zenzai_fixed_size_heap_tests.rs`::test_insert_if_possible_keeps_top_k_elements / test_insert_if_possible_return_value_when_full |
| ZenzaiTests.testIncrementalLatticeMatchesFullRebuildForRomanAndAZIKTailRewrites | `zenzai_converter_tests.rs`::test_incremental_lattice_matches_full_rebuild_for_roman_and_azik_tail_rewrites |

追加の Rust テスト（Swift に対応なし）: `zenzai_fixed_size_heap_tests.rs`::heap_matches_swift_collections_with_many_ties（`tests/golden/heap.json` の照合。swift-collections 1.7.7 の `Heap` の同点時の挙動）。

移していないもの: ZenzaiTests の残り 14 件と ZenzaiTypoFingerprintTests の 1 件。全体が `#if Zenzai || ZenzaiCPU` の中で、zenz のモデル（`zenz.gguf` など）・n-gram のファイル・環境変数が要る（モデルは取得しない方針）。名前は `zenzai_converter_tests.rs` の先頭に書いてある。モデルが要る確認（実推論・上位候補の一致）は未実施。

### ConverterAPI → `crates/kana-kanji-converter/tests/converter_api_*.rs`（Swift 73 件を移した。Zenzai のモデルが要るものは未移植）

Swift のソース → Rust（`src/converter_api/`）: `KanaKanjiConverter.swift` → `kana_kanji_converter.rs`（セッション・学習・モデル）・`converter_candidates.rs`（候補の組み立て）・`converter_process_result.rs`（`processResult`・`convertToLattice`）、`Candidate.swift` → `candidate.rs`、`ConvertRequestOptions.swift` → `convert_request_options.rs`、`TemplateData.swift` → `template_data.rs`、`SpecialConversion/` → `special_conversion/`、`Replacer/` → `replacer/`、`Session/` → `session/`。
Zenzai 側は `conversion_algorithms::zenzai` の本物を使う（仮置きの `zenzai_shim` は廃止）。既定のビルドでは `Zenz::shared` が必ず失敗し、`getModel` は nil を返す（元の Windows ビルドと同じ）。

Foundation の暦・乱数に頼る所は、時刻（UNIX 秒と UTC との差）や乱数を引数に取れる形にした。`DateFormatter`（ICU の日付パターン）は `date_format.rs`・`era_table.rs`（元号 233 件を Swift で実測）、`applyingTransform(.fullwidthToHalfwidth)` は `width_table.rs`（U+0000–U+2FFFF を 1 文字ずつ実測した表）で再現した。

| Swift（ファイル・クラス） | Rust（ファイル） | 件数 |
| --- | --- | --- |
| ConverterAPI/CandidateTests・KanaKanjiConverterModuleTests・CommaSeparatedNumberConversionTests・EmailAddressConversionTests・ConverterTests・TimeExpressionTests・UnicodeConversionTests・WarekiConversionTests・TemplateConversionTests | `converter_api_{candidate,kana_kanji_converter_module,comma_separated_number,email_address_conversion,converter,time_expression,unicode_conversion,wareki_conversion,template_conversion}_tests.rs` | 11 |
| ConverterAPI/EnglishDictionaryTests | `converter_api_english_dictionary_tests.rs` | 11 |
| ConverterAPI/PredictiveInputCacheTests | `converter_api_predictive_input_cache_tests.rs` | 9 |
| DefaultDictionary/TextReplacerTests | `converter_api_text_replacer_tests.rs`（絵文字辞書 E16.0 を直接指す） | 1 |
| DefaultDictionary/AncoSessionRequestTests・ConverterSessionTests・ScenarioTests・AncoSessionTests | `converter_api_{anco_session_request,converter_session,scenario,anco_session}_tests.rs` | 3・3・3・10 |
| DefaultDictionary/ConverterTests（実辞書） | `converter_api_default_dictionary_converter_tests.rs`（正解表は Swift のソースから機械抽出） | 16 |
| DefaultDictionary/MozcCommandTests | `converter_api_mozc_command_tests.rs`（`MozcCommand` もテスト側に移した） | 4 |
| ZenzPromptBuilderTests の 2 件（`testZenzaiMemoizationCacheSurvivesStopComposition`・`...IsScopedToConverterAndCanBePurged`） | `converter_api_zenzai_memoization_cache_tests.rs`（`===` は `Arc::ptr_eq`） | 2 |

テスト名は Swift の名前の snake_case。DicdataStoreTests（11 件）は `dictionary_management_default_dictionary_dicdata_store_tests.rs`（前の担当）。

移していないもの: `ConverterTests.testMozcEvaluationData`（`#if os(macOS)` 限定でネットワークが要る）、`ZenzaiTests`・`ZenzaiTypoFingerprintTests`（`#if Zenzai || ZenzaiCPU`。モデルと環境変数が要る。Windows のベースライン外）。

Swift の実測との照合（`tests/converter_api_golden.rs`、データは `tests/golden/api_*.json`・`template_*.json`）:

- `test_request_candidates_matches_swift`: `requestCandidates` の最終の候補一覧（文字列・読み・値のビット・合成長・lastMid・data 件数）を 1005 件（`conversion_inputs.json` の 579 件に N_best・誤り補正・ローマ字かな・英語候補・全角半角・完全一致・学習の有無を決定的な乱数で組み合わせたもの、`app-inputs.jsonl` の run 系、特殊変換・絵文字・AZIK など）で照合する。Zenzai なし。同点（値のビットが同じ）はグループ内を順不同、グループ間を順序込みで比べ、N_best の切れ目にかかる最後のグループは値と件数だけ比べる（ADR-010）。`parseTemplate` を通る候補（実行時刻で変わる）の text は、data の word の連結に置き換えて比べる。学習ありのケースは、先頭の候補を確定して学習したあとの 2 回目も比べる。
- 1005 件が一致。ただし 11 件は Swift 自身が実行ごとに結果を変えるケース（Dictionary・Set のハッシュ乱数。`app-cases/known-ties.md` に証拠）なので、`main`・`prediction` は `tests/golden/api_variants.json`（Swift を 6 回動かして観測した全ての結果）のどれかと、件数・値の並び・候補の集まりが一致すればよい（並びと、同じ text をまとめるとき残るほうは比べない）。`first`・`english` は揺れないので通常どおり比べる。
- `test_date_formatter_matches_swift`: `DateFormatter` 3192 件（ja_JP・en_US、gregorian・japanese、G y M L d E a h H K k m s S と引用符、改暦前のユリウス暦、元号 233 件）。`D`・`w`・`Q`・`u`・`e`・`c`・`z`・`Z` の各文字は対応していない（テンプレートの書式で使われる範囲を超える）。
- `test_width_transform_matches_swift`: `fullwidthToHalfwidth` の順・逆（U+0000–U+2FFFF の全文字）。

### KanaKanjiConverterModuleWithDefaultDictionary → `crates/kana-kanji-converter-default-dictionary/`（Swift のテストは移すものなし。Rust の新規 16 件）

Swift のソース → Rust（`src/`）: `KanaKanjiConverterModuleWithDefaultDictionary.swift` の `DicdataStore.withDefaultDictionary` → `default_dictionary::dicdata_store_with_default_dictionary`、`KanaKanjiConverter.withDefaultDictionary` → `converter_with_default_dictionary`、`TextReplacer.withDefaultEmojiDictionary` → `text_replacer_with_default_emoji_dictionary`、`AncoSession+DefaultDictionary.swift` の `init(defaultDictionaryRequestOptions:...)` → `anco_session_with_default_dictionary`（`requestOptions` 以外の引数は `AncoSessionOptions`。既定値は元と同じ）。`Bundle.module` の解決は `resource_bundle::ResourceBundle`。`@_exported import KanaKanjiConverterModule` は `pub use kana_kanji_converter`。

上の4つは、バンドルが無いとき `Err(DefaultDictionaryError)`（元は `fatalError`）。置き場所が決まるまでの入口として、フォルダー・ファイルを引数で受ける形も公開する: `dicdata_store_with_dictionary_directory`・`converter_with_dictionary_directory`・`text_replacer_with_emoji_dictionary_file`・`anco_session_with_dictionary_directory`、バンドルのフォルダーを直接指す `ResourceBundle::at`。iOS・macOS の分岐（`Bundle.module.bundleURL`、OS の版による絵文字辞書の切り替え）は Windows で動かないので移していない。

Swift の `.withDefaultDictionary` を使うテストは、`swift-test-baseline.md` の Windows で通る 220 件では、`ConverterTests`（16 件）・`ConverterSessionTests`（3）・`DicdataStoreTests`（11）・`TextReplacerTests`（1）・`ScenarioTests`（3）・`AncoSessionTests`（10）で、すべて wave 1 で移している。残りの `ZenzaiTests` 14 件・`ZenzaiTypoFingerprintTests` 1 件は `#if Zenzai || ZenzaiCPU` の中でモデルが要り、基準の外（未移植のまま）。このため wave 2 で新しく移す Swift テストは 0 件。

Rust の新規テスト（`tests/default_dictionary_tests.rs`、16 件）: バンドルの探し方（下の実測 A・B・C・D と、探す順、候補なし、テストの実行ファイルの隣では `Err` になること、名前の定数）、`*_with_dictionary_directory` の4つが実辞書で変換・検索・絵文字検索・セッション入力を行えること（期待値は既存のテストと同じ）、`AncoSessionOptions` の既定値、再エクスポート。

### Bundle.module の解決（Windows、Swift 6.4.3 の実測）

`tools/swift-golden/converter` の `BundleGolden resolve` で、`swift build`（SwiftPM の新しいビルド。出力は `.build/out/Products/Release-windows-x86_64`）がまとめた `KanaKanjiConverterModuleWithDefaultDictionary` の `resource_bundle_accessor.swift`（`DerivedSources` に生成される）と、実行結果を確かめた。

- バンドルは実行ファイルと同じフォルダーにできる `AzooKeyKanaKanjiConverter_KanaKanjiConverterModuleWithDefaultDictionary.bundle`（`<パッケージ名>_<対象名>.bundle`。古い SwiftPM の `.resources` ではない）。中身は `Dictionary/`・`EmojiDictionary/`・`Info.plist`（`.copy` の資源は元のフォルダー名のまま）。
- 生成された accessor は、`Bundle.main.resourceURL`・`Bundle(for:).resourceURL`・`Bundle.main.bundleURL` の順に、直下の `<バンドル名>.bundle` を `Bundle(url:)` で開く。`DEBUG` ビルドだけ環境変数 `PACKAGE_RESOURCE_BUNDLE_PATH`（または `..._URL`）が先頭に入る。**ビルド時の絶対パスへの退避は無い**（ビルドの絶対パスは accessor に埋め込まれていない）。見つからなければ `fatalError("unable to find bundle named ...")`。
- Windows の実行ファイルでは、上の3つはすべて実行ファイルのあるフォルダー（`Bundle.main.resourceURL`＝`bundleURL`＝`executablePath` の親。実測）。作業フォルダー・相対パスでの起動・PATH 経由の起動では変わらない（実行ファイルの実パスから決まる）。
- URL の `path` は `/` 区切り（`D:/Dev/...`）。辞書は `<バンドル>/Dictionary`（`resourceURL` はバンドルのフォルダーそのもの）で、絵文字辞書は `<バンドル>/EmojiDictionary/emoji_all_E16.0.txt`。

実験（`BundleGolden.exe` を別フォルダーへコピーして実行。終了コードと結果）:

| | 配置 | 結果 |
| --- | --- | --- |
| A | 実行ファイルだけ（作業フォルダーにバンドルあり） | `fatalError`、終了コード `-1073741795`（`0xC000001D`）、標準エラーに `unable to find bundle named ...` |
| A2 | A と同じで `PACKAGE_RESOURCE_BUNDLE_PATH` を設定（release） | A と同じ（環境変数は release で無視） |
| B | 実行ファイルの隣にバンドル、別の作業フォルダー | 成功。辞書は `<実行ファイルのフォルダー>/<バンドル名>.bundle/Dictionary`、絵文字辞書も読める |
| C | 実行ファイルの隣に空の `.bundle` フォルダー | 成功（中身は見ない）。辞書のフォルダーは存在せず、`TextReplacer` は空（`isEmpty`。停止しない） |
| D | `.bundle` という名前のファイル | `fatalError`（フォルダーでないと採用されない） |
| E・F | 相対パス・PATH 経由で起動 | B と同じ（実行ファイルの実パスから決まる） |

Rust（`ResourceBundle::locate`）: `std::env::current_exe()` の親フォルダー直下の `<バンドル名>.bundle` がフォルダーなら採用する（上の3つの探す場所が同じなので1つにまとめた）。`Bundle(for:)` が別の場所を指す場合（Swift の DLL から読む場合）は再現しない。

元と違う挙動: 資源バンドルが無いとき、Swift は `fatalError` でプロセスごと落ちる。Rust は `Err(DefaultDictionaryError::ResourceBundleNotFound { searched })`（探した場所つき）、実行ファイルの場所を取れないときは `ExecutablePathUnavailable` を返す。client の DLL は全アプリに読み込まれるので（`AGENTS.md`）、落とさない。`PACKAGE_RESOURCE_BUNDLE_PATH`（DEBUG のみ）は移していない。

## wave 0 で Swift に合わせた挙動（実測）

- `Data.toArray`: 空は `[]`、端数のバイトは切り捨て。
- `Float`/`Double` の `description`: 指数表記になる境界（Float は 2^24 超または 1e-4 未満、Double は 2^53 超または 1e-4 未満）と、中間値を偶数へ丸める桁。
- `Character.isLowercase`/`isUppercase`: 1 スカラーは Swift の全スカラー実測表で判定する（式では表せない）。複数スカラーは「小文字化で変わらず、かつ（大文字化または小文字化で変わる）」（isUppercase は「大文字化で変わらず、かつ小文字化で変わる」）。
- `replacingOccurrences`: Foundation と同じく正規等価で一致を探す（`か\u{3099}` と `が`、`\u{37E}` と `;`、`\u{212A}` と `K` など）。一致の直後に結合文字（Grapheme_Extend・絵文字の肌色修飾子。ZWJ と SpacingMark は除く）が続くか、ハングル字母が続く（`ᄒ` の直後の `ᅡ`・`ᄒ` など）とその位置は置換されない。直前の文字は関係しない。
- トークナイザ: 語彙に無いバイト文字（半角空白・改行など 24 個）は、UTF-8 の 1 バイトにつき `[UNK]`（ID 0）を出す（空白 1 個が `[0, 0]`）。`tokenizers` crate は黙って捨てるため使わず、Swift の手順（added token の切り出し → 正規表現の分割 → byte-level BPE → 語彙外は `<0xNN>`＝[UNK]）を自前で書いた。高速経路は 1 スカラーごとにキャッシュ付きで encode し、`"<s>"` を含む入力でも added token にならない（全文 encode は ID 2 になる）。
- 全文 encode の added token 切り出しは、元の `split(by:)` が UTF-16 の位置を書記素の個数として使う不具合ごと再現する（`"😀<s>abc"` は `[5247, 31, 2, 69, 70]`。`slow_extra.json` に実測 25 件を追加）。
- 元と違う点: Swift の `Character` は `Character(String)` で表す。確率・コストは `PValue = f32`。

### Unicode の版の差（Rust 1.100 と Swift 6.4.3）

Swift 6.4.3 の Unicode は Rust 側より古い版と新しい版が混ざり、全スカラーで比べると差がある（`tools/swift-golden` の `GoldenGen unicode` で実測）。次は **Swift の実測表を同梱して固定**した（`crates/swift-utils/src/swift_unicode_tables.rs`。`tools/swift-golden/gen-rust-tables.ts` で生成。`regex` への依存は外した）。照合は全 1,114,112 スカラーで差 0（`tests/swift_unicode.rs`）。

| 項目 | Rust 標準ライブラリとの差 |
|---|---|
| `isLowercase`（1 スカラー） | 145 |
| `isUppercase`（1 スカラー） | 152 |
| `uppercased` | 4（U+0277・U+027C・U+AB4B・U+AB4C。Swift は変えない） |
| `replacingOccurrences` の直後で止まる集合 | 70 |
| NFC・NFD（unicode-normalization） | NFC 全スカラーで差 0、NFD も差 0（標準ライブラリの `==` と同じ内部実装と比較。Foundation の NFD とは別） |
| `\p{L}`・`\p{N}`・`\p{Z}`・`\s`（全文 encode） | 表で固定（全スカラー一致） |

**表で固定せず、差のまま残したもの**（unicode-segmentation の書記素分割）:

- Swift が Extend とみなさない 37 スカラーを unicode-segmentation は Extend とみなす（U+05C8・U+05C9・U+0B53・U+0B54・U+1ADE・U+1ADF・U+1AEC...U+1AF0・U+10ECB...U+10ECF・U+10EF0...U+10EF9・U+11DF0・U+1D127・U+1D128・U+1D250...U+1D252・U+1D25B・U+1D25C・U+1D25F・U+1D280・U+1D281）。直前の文字とくっつくかどうかだけが違う。
- 直前に子音の無い Virama（U+094D・U+09CD・U+1B44）の直後に子音（क・ष・ক など）が来る列を、Rust は 1 つの書記素にし、Swift は 2 つに分ける（代表列 19,857 件のうち 321 件。差はすべてこの形）。
- 影響: `Character::new`・全文 encode の added token 切り出し・`characters()` の分割がこの列・文字でだけ Swift と違う。照合のテストはこの差を件数込みで固定している（差が増えると失敗する）。

**`replacing_occurrences` の残る差**: U+0344 を含む入力だけ Foundation と一致しない（照合 12,005 件中 3 件。Foundation は U+0344 を U+0308 U+0301 と等価に扱わない）。それ以外は 12,002 件が一致。

### 照合用ツール

`tools/swift-golden/`（README に手順）: Swift で golden（`swift_utils.json`・`tokenizer.json`・`slow_extra.json`・`unicode.json`・`segmentation.json`・`replace.json`・`dictionary.json`）を作り直す小さな Swift パッケージ。新しいモード: `memory`（`memory.json`。LearningMemory・ユーザー辞書・一時学習の操作列と全ファイル）、`memory-cross`（入力に `memory.json`、2つ目の入力に辞書の場所を渡し、Rust が書いたファイルを Swift に読ませて照合）、`dicdata`（`dicdata.json`。spell-out・静的表・JapaneseNumber・`Character.isNumber` の範囲）。`run.ps1 <Mode> <Out> [In] [In2]`。

`Float(String)` の照合（`crates/swift-utils/tests/golden/float_parse.json`、`tests/float_parse.rs`）: 1 ファイルの Swift（入力文字列を 1 行ずつ読み、`Float(s)?.bitPattern` か `null` を `[入力, 値]` の JSON 配列で書く）を `swiftc` でビルドし、`tools/swift.ps1` と同じ VS 開発環境・Runtimes の PATH で実行して作る（出力はパイプでなくファイルへ直接書く。Windows の PowerShell で文字化けする）。Rust 側は `swift_utils::float_parse::swift_float`（16 進・`nan(payload)`・`snan` が標準の `f32::from_str` と違う）。

`tools/swift-golden/converter/`（別パッケージ。`engine` を path 依存にして本物の `KanaKanjiConverterModule` を `@testable import` し、`Kana2Kanji` の変換本体を動かす。README に手順）: モード `ConverterGolden <出力> <入力一覧> <Dictionary フォルダー>`（`run.ps1 <出力> <入力一覧> <辞書>`、約 2 分）。`conversion_inputs.json`（579 件）の各入力について、全文変換・1 文字ずつの入力・`no_change`・接頭辞制約・増分キャッシュ・変換中の予測・確定後の予測・ゼロヒント予測・文節確定後の結果を `conversion_algorithms.json` に書く。照合は `crates/kana-kanji-converter/tests/conversion_algorithms_golden.rs`。親の `swift-golden` の既存モードは変えていない。

`heap` モード（`tools/swift-golden`。`run.ps1 heap <出力>`、出力先は `kana-kanji-converter\tests\golden\heap.json`、使うテストは `tests\zenzai_fixed_size_heap_tests.rs`）: swift-collections 1.7.7 の `Heap` に、同点の多い値（キーと通し番号の組を、キーだけで比べる）を insert・replaceMin・replaceMax・popMin・popMax の操作列で与え、1 操作ごとの戻り値・unordered・max・min を記録する。10 ケース・3200 操作。Rust の `zenz/heap.rs`（手移植）がすべて一致する。既存のモードは変えていない。

`tools/swift-golden/converter` の `ApiGolden` ターゲット（`run.ps1 -Target ApiGolden -ApiArgs <モード>,<引数>...`。既存の `ConverterGolden` は変えていない）: `api <出力> <入力> <辞書> <絵文字ファイル>`（`KanaKanjiConverter.requestCandidates` の最終候補。`tests/golden/api_inputs.json` → `api_golden.json`）、`template <出力> <入力>`（`DateFormatter`。GMT 固定で秒と UTC との差を引数に取る。`template_inputs.json` → `template_golden.json`）、`width <出力>`（全角半角の変換表。`api_width.json`）、`eras <出力>`（和暦の元号表。`api_eras.json`）。

`tools/swift-golden/converter` の `BundleGolden` ターゲット（`run.ps1 -Target BundleGolden` でビルドし、できた `BundleGolden.exe`〔`.build/out/Products/Release-windows-x86_64`〕を `resolve` で実行する。出力は JSON で、出力先を省くと標準出力。既存のターゲットは変えていない）: `Bundle.module` の解決の実測。結果は「Bundle.module の解決」。Swift を動かすときは `Runtimes` を PATH に入れる。

### CliTool（wave 3）→ `crates/anco-cli/`（Swift に `CliTool` のテストは無い。Rust の新規 28 件）

Swift のソース → Rust（`src/`）: `Anco.swift`＋swift-argument-parser の解析 → `anco.rs`・`argument_parser.rs`（`SplitArguments`・`LenientParser`・エラー文言・「Did you mean」を移した最小実装）。`SharedConversionOptions.swift` と各コマンドの引数 → `options.rs`。`RunCommand`・`SessionCommand`・`EvaluateCommand`・`ZenzEvaluateCommand` → 同名の `*_command.rs`。`--help` の本文は元の実出力を `help_text.rs` に静的文字列で持つ（幅 80）。Foundation の出力（`URL.description`・`NSError`・`UUID`・CRT の `\r\n`）→ `foundation.rs`。`JSONEncoder`（prettyPrinted・sortedKeys）と `DecodingError` の文言 → `json.rs`。

- 単体テスト（`src/` 内、18 件）: 引数の分解・Levenshtein、Foundation の文字列、JSON の符号化・復号、評価の順位とエントロピー。
- `tests/cli_tests.rs`（10 件）: ヘルプの同値（`--help`・`-h`・`help X`・`--help-hidden`）と CRLF、「Did you mean」、不正値の Help 行、余分な値、検証エラーのルート usage、fallback に回る形、辞書バンドルが無いときのエラー（ADR-020）、zenz_evaluate・evaluate のエラー。
- `rust-anything app replay`（`rust/app` を `anco.exe` にして 577 ケース）: 577/577 一致、fallback 0%。evaluate の成功系・zenz_evaluate・help は記録が 0 件なので、元の `CliTool.exe` と作業フォルダーを分けて 100 件ほど突き合わせた（差は下の「元と違う挙動」だけ）。

Windows の標準出力は CRT のテキストモードで `\n` が `\r\n` になる。ライブラリ側の `print` の移し（`println!` 7 箇所）を `swift_utils::stdout::print_line` に変えた（`debug!` も同じ）。

元と違う挙動（元が異常終了する経路は `Err` で終了コード 1 を返す）:
- `--config_n_best=-7`（負の値。元は終了コード 29）
- `session` の `:tc` と `--config_typo_ngram_n 0`（元は `precondition`、29）
- `zenz_evaluate` の `--zenz` が空、または閉じていない `[` で始まる（元は `URL(string:)!`、29）
- 辞書バンドルが無い（元は `fatalError`、ADR-020）
- NSError の `UserInfo` のキー順は元が実行ごとに変わる。Rust は固定

元の不具合のまま残したもの: `--zenz` を渡しても Zenzai は動かない（Windows の元がトレイトなしビルド）、`zenz_evaluate` は常に `Failed to initialize zenz model`、`--enable_memory` で作る一時フォルダーは消さない、`session --replay` に空行を除く改行（U+0085・U+2028・U+2029 を含む）で区切る。

（wave 3 の時点で fallback に回していた `dict`・`ngram`・`help dict`・`help ngram`・補完スクリプト・`--experimental-dump-help` は wave 4 で移した。）

### CliTool の dict・ngram・help・補完（wave 4）→ `crates/anco-cli/`、`crates/efficient-ngram/src/trainer.rs`

Swift のソース → Rust: `DictCommands/ReadCommand.swift` → `dict_read_command.rs`（Swift `Regex` の `wholeMatch` は `fancy-regex`、構文の差は `translate_pattern`。`sorted(by:)` の並びは `swift_sort.rs` が `_stableSortImpl` を逐語で移した）。`BuildCommand.swift` → `dict_build_command.rs`（`char2UInt8` の 234 文字は `dict_chars.rs`、LOUDS の書き出しは `kana_kanji_converter::dictionary_management::data_structure` と `swift_utils::file_system`）。`NGramCommands/` → `ngram_command.rs`。`EfficientNGram/Trainer.swift` の `trainNGramFromFile` → `efficient-ngram/src/trainer.rs`（Windows の元は `fatalError` なので常に `Err`）、`generateText` は wave 0 の `generate_text`（常に "[Error] Unsupported"）。`trainNGram`・`readLinesFromFile` は Windows の元に無い（`#if canImport(SwiftyMarisa) && Zenzai` の中）ので、移すものが無い。`help`・補完・ダンプは `anco.rs` の `Node` 木が引数を下りて決め、本文は元の実出力を `src/assets/` に持つ（`include_str!`）。

- 単体テスト: `swift_sort.rs`（3）、`dict_read_command.rs`（5）、`efficient-ngram/src/trainer.rs`、引数解析の追加分。
- `tests/dict_ngram_tests.rs`（14 件）と `tests/cli_tests.rs`: help の同値、枝コマンドの未知語、補完・ダンプ、train の停止、inference、dict read、dict build（出力のバイトと停止）。
- 記録（`app-cases/w4-*`、147 件、既存 577 件は変えていない）: help・補完・ダンプ・引数の誤り・`ngram`・`dict read`（単一シャードの ヰ・ヱ・Q・A）・`dict build`（`fs.sandbox`）。`rust-anything app replay` は 724/724 一致、fallback 0%。
- Swift のテスト: dict・ngram に当たるものは無い。`EfficientNGramTests` の Trainer 系は Windows の元ではコンパイルされない（`swift-test-baseline.md`）。

元の不具合のまま残したもの: `dict read` の ruby 比較子が狭義弱順序でない（手順ごと移した）、`dict build` の `.newlines` 分割（CRLF で空要素、`mm.csv` の末尾改行で余分な -30）、`c/*.csv` のカンマの無い行（末尾改行・CRLF を含む）で範囲外参照の停止、`-v`（verbose）が無効、`ngram train` が必ず `fatalError` で停止（終了コード 0xC000001D、標準出力はバッファごと失われる）、`ngram inference` が必ず "[Error] Unsupported"。
元と違う挙動: 正規表現の構文エラーの文言（ADR-007）、複数シャードの `dict read` は元が実行ごとに順序を変える（ADR-010、Rust は初出順）、後方先読みは元と同じくエラー。
