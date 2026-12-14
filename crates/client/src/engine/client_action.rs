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

    MoveCursor(i32),
    EditClauses(ClauseEdit),
    SetSelection(SetSelectionType),

    SetIMEMode(InputMode),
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
    /// 候補の一覧を開いたまま、ページを移る
    Page(i32),
    /// 文節変換をやめて、入力中に戻る
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SetTextType {
    Hiragana,     // F6
    Katakana,     // F7
    HalfKatakana, // F8
    FullLatin,    // F9
    HalfLatin,    // F10
}
