use super::{input_mode::InputMode, ipc_service::Wait};

/// 再変換のために選択されていた文字列。文書の本文なので、ログに中身を出さない。
#[derive(Clone, PartialEq)]
pub struct SelectedText(pub String);

impl std::fmt::Debug for SelectedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SelectedText(..)")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClientAction {
    StartComposition,
    EndComposition,
    /// 選択している文字列を変換し直して、入力（文節の変換）を始める
    Reconvert(SelectedText),
    /// 再変換を取り消す。全体が再変換のままなら元の文字列を書き戻し、一部を確定した後なら
    /// 表示中の文字列を残す。続けて `EndComposition` で終える（学習しない）
    RestoreOriginal,
    /// 選択している文章の言い換え方の一覧を出す。文書は書き換えない
    Rewrite(SelectedText),
    /// 言い換え方の一覧の中で動く。文書は書き換えない
    SelectRewrite(SetSelectionType),
    /// 選んでいる言い換え方の案を頼む。できているか、待っていれば何もしない
    RequestRewrite,
    /// 選んでいる言い換え方の案に置き換える。続けて `EndComposition` で終える（学習しない）
    AcceptRewrite,
    /// 言い換えをやめ、選択した文章を残して、その後ろから打った文字で入力を始める
    TypeAfterSelection(String),

    AppendText(String),
    /// server に送れていない文字を、入力の初めから送り直す
    Resend(Wait),
    /// 入力中にせず、そのまま挿入する。
    InsertText(String),
    RemoveText,
    /// 入力中の文字を、文書へ書き込まずに捨てる。
    CancelText,
    /// 変換を取り消して、かなの読みの表示に戻す（ライブ変換を使わないとき）。
    ShowReading,
    ShrinkText(String),
    /// 表示している全体を確定して、次の入力を始める。
    CommitAndType(String),

    SetTextWithType(SetTextType),
    /// 無変換キー。ひらがな → 全角カタカナ → 半角カタカナの順に切り替える
    CycleKana,
    /// 入力中に先頭の文節だけを確定して、残りは入力中のままにする（ATOK の部分確定）
    CommitHead,
    /// 注目文節の先頭（`last` なら末尾）の 1 字だけを確定し、残りの字は捨てる（ATOK）
    CommitChar {
        last: bool,
    },
    /// 候補の番号選びをやめる（Microsoft IME の一覧を閉じる操作）
    CloseList,
    /// 選んでいる候補の、学習で覚えた語を忘れる（候補一覧で Delete）
    ForgetCandidate,
    /// 一覧のこの行の、学習で覚えた語を忘れる（候補ウィンドウの×）
    ForgetRow(i32),

    MoveCursor(i32),
    EditClauses(ClauseEdit),
    SetSelection(SetSelectionType),

    SetIMEMode(InputMode),
}

impl ClientAction {
    /// 候補一覧の中で選ぶ操作か。2 ページ目以降の候補を選んでいれば、一覧を広げて出す。
    /// ほかの操作は一覧を 1 列に戻す。
    pub fn keeps_expanded_list(&self) -> bool {
        matches!(
            self,
            ClientAction::SetSelection(_)
                | ClientAction::ForgetCandidate
                | ClientAction::ForgetRow(_)
                | ClientAction::EditClauses(
                    ClauseEdit::Next | ClauseEdit::Previous | ClauseEdit::Page(_)
                )
        )
    }

    /// 打った文字を足す操作か。
    pub fn types_text(&self) -> bool {
        matches!(
            self,
            ClientAction::AppendText(text)
                | ClientAction::CommitAndType(text)
                | ClientAction::TypeAfterSelection(text)
                | ClientAction::ShrinkText(text)
                | ClientAction::EditClauses(ClauseEdit::Insert(text))
                if !text.is_empty()
        )
    }

    /// server に新しい入力を始めさせる操作か。context_at_start でも、この前には前後の文章を送る。
    ///
    /// server は入力が終わる（確定の `ClearText`）と予測の対応と欄の種類を忘れるので、確定してすぐ次を
    /// 打つ `CommitAndType` でも送り直す。
    pub fn starts_input(&self) -> bool {
        matches!(
            self,
            ClientAction::StartComposition
                | ClientAction::Reconvert(_)
                | ClientAction::CommitAndType(_)
                | ClientAction::Resend(_)
        )
    }

    /// server が前後の文章を使って変換する操作か。
    ///
    /// server の `list_choices` は Zenzai を切るので、文節の候補を選ぶだけの操作は使わない。
    /// そちらで Zenzai を有効にするなら、ここも直すこと。
    pub fn uses_context(&self) -> bool {
        match self {
            ClientAction::AppendText(_)
            | ClientAction::Resend(_)
            | ClientAction::RemoveText
            | ClientAction::MoveCursor(_)
            | ClientAction::ShrinkText(_)
            | ClientAction::CommitAndType(_)
            | ClientAction::CommitHead
            | ClientAction::Reconvert(_) => true,
            ClientAction::EditClauses(edit) => edit.uses_context(),
            ClientAction::StartComposition
            | ClientAction::EndComposition
            | ClientAction::RestoreOriginal
            | ClientAction::Rewrite(_)
            | ClientAction::SelectRewrite(_)
            | ClientAction::RequestRewrite
            | ClientAction::AcceptRewrite
            | ClientAction::TypeAfterSelection(_)
            | ClientAction::InsertText(_)
            | ClientAction::CancelText
            | ClientAction::ShowReading
            | ClientAction::SetTextWithType(_)
            | ClientAction::CycleKana
            | ClientAction::CommitChar { .. }
            | ClientAction::CloseList
            | ClientAction::ForgetCandidate
            | ClientAction::ForgetRow(_)
            | ClientAction::SetSelection(_)
            | ClientAction::SetIMEMode(_) => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SetSelectionType {
    Up,
    Down,
    Number(i32),
}

/// 文節変換の操作
#[derive(Debug, Clone, PartialEq)]
pub enum ClauseEdit {
    /// 入力全体を文節に分けて、変換を始める
    Start,
    /// 注目文節を移す（±1）
    Focus(i32),
    /// 注目文節を伸び縮みさせる（±1 字）
    Resize(i32),
    Next,
    Previous,
    Choose(i32),
    /// 注目文節の文字列を置き換える（F6〜F10・無変換）
    SetText(String),
    /// 注目文節だけを決定する。先頭から続く決定済みは確定する
    Decide,
    /// 注目文節を読みに戻して、注目を外す（Microsoft IME の Esc）
    Revert,
    /// 注目文節の末尾の 1 字を消して、注目を外す（Microsoft IME の Backspace）
    DeleteChar,
    /// 注目文節を消す（ATOK の Shift+Delete）
    DeleteClause,
    /// 注目を外した文節の末尾に打ち足す（Microsoft IME の Esc・Backspace の後の入力）
    Insert(String),
    /// 番号の候補を選んで、一覧を開いた状態にする（ページの移動にも使う）
    Page(i32),
    /// 文節変換をやめて、入力中に戻る
    Cancel,
}

impl ClauseEdit {
    /// 開いている一覧を開いたままにする操作か（文節を移す・伸び縮みさせる・注目を決定して次へ進む）。
    pub fn keeps_list_open(&self) -> bool {
        matches!(
            self,
            ClauseEdit::Focus(_) | ClauseEdit::Resize(_) | ClauseEdit::Decide
        )
    }

    /// server が文節を分け直す（変換する）操作か。
    fn uses_context(&self) -> bool {
        match self {
            ClauseEdit::Start | ClauseEdit::Resize(_) | ClauseEdit::Cancel => true,
            ClauseEdit::Focus(_)
            | ClauseEdit::Next
            | ClauseEdit::Previous
            | ClauseEdit::Choose(_)
            | ClauseEdit::SetText(_)
            | ClauseEdit::Decide
            | ClauseEdit::Revert
            | ClauseEdit::DeleteChar
            | ClauseEdit::DeleteClause
            | ClauseEdit::Insert(_)
            | ClauseEdit::Page(_) => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SetTextType {
    Hiragana,
    Katakana,
    HalfKatakana,
    FullLatin,
    HalfLatin,
}
