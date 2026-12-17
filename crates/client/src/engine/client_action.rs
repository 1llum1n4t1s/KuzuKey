use super::input_mode::InputMode;

#[derive(Debug, Clone, PartialEq)]
pub enum ClientAction {
    StartComposition,
    EndComposition,

    AppendText(String),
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
    /// 無変換キー。全角カタカナ → 半角カタカナ → ひらがなの順に切り替える
    CycleKana,
    /// 入力中に先頭の文節だけを確定して、残りは入力中のままにする（ATOK の部分確定）
    CommitHead,
    /// 注目文節の先頭（`last` なら末尾）の 1 字だけを確定し、残りの字は捨てる（ATOK）
    CommitChar {
        last: bool,
    },
    /// 候補の番号選びをやめる（Microsoft IME の一覧を閉じる操作）
    CloseList,
    /// 候補一覧を横に広げる
    ExpandList,
    /// 選んでいる候補の、学習で覚えた語を忘れる（候補一覧で Delete）
    ForgetCandidate,

    MoveCursor(i32),
    EditClauses(ClauseEdit),
    SetSelection(SetSelectionType),

    SetIMEMode(InputMode),
}

impl ClientAction {
    /// 広げた候補一覧のまま、続けて候補を選べる操作か。ほかの操作は一覧を元の 1 列に戻す。
    pub fn keeps_expanded_list(&self) -> bool {
        matches!(
            self,
            ClientAction::ExpandList
                | ClientAction::SetSelection(_)
                | ClientAction::ForgetCandidate
                | ClientAction::EditClauses(
                    ClauseEdit::Next | ClauseEdit::Previous | ClauseEdit::Page(_)
                )
        )
    }

    /// server が前後の文章を使って変換する操作か。
    ///
    /// server の `list_choices` は Zenzai を切るので、文節の候補を選ぶだけの操作は使わない。
    /// そちらで Zenzai を有効にするなら、ここも直すこと。
    pub fn uses_context(&self) -> bool {
        match self {
            ClientAction::AppendText(_)
            | ClientAction::RemoveText
            | ClientAction::MoveCursor(_)
            | ClientAction::ShrinkText(_)
            | ClientAction::CommitAndType(_)
            | ClientAction::CommitHead => true,
            ClientAction::EditClauses(edit) => edit.uses_context(),
            // StartComposition は、必ず AppendText と一緒に来る
            ClientAction::StartComposition
            | ClientAction::EndComposition
            | ClientAction::InsertText(_)
            | ClientAction::CancelText
            | ClientAction::ShowReading
            | ClientAction::SetTextWithType(_)
            | ClientAction::CycleKana
            | ClientAction::CommitChar { .. }
            | ClientAction::CloseList
            | ClientAction::ExpandList
            | ClientAction::ForgetCandidate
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
    /// 先頭の文節だけを確定する
    CommitFirst,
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
    /// 開いている一覧を開いたままにする操作か（文節を移す・伸び縮みさせる・先頭を確定して次へ進む）。
    pub fn keeps_list_open(&self) -> bool {
        matches!(
            self,
            ClauseEdit::Focus(_) | ClauseEdit::Resize(_) | ClauseEdit::CommitFirst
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
            | ClauseEdit::CommitFirst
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
    Hiragana,     // F6
    Katakana,     // F7
    HalfKatakana, // F8
    FullLatin,    // F9
    HalfLatin,    // F10
}
