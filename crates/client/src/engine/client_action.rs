use super::input_mode::InputMode;

#[derive(Debug, PartialEq)]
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

    SetTextWithType(SetTextType),

    MoveCursor(i32),
    EditClauses(ClauseEdit),
    SetSelection(SetSelectionType),

    SetIMEMode(InputMode),
}

#[derive(Debug, PartialEq)]
pub enum SetSelectionType {
    Up,
    Down,
    Number(i32),
}

/// 文節変換の操作
#[derive(Debug, PartialEq)]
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
    /// 文節変換をやめて、入力中に戻る
    Cancel,
}

#[derive(Debug, PartialEq)]
pub enum SetTextType {
    Hiragana,     // F6
    Katakana,     // F7
    HalfKatakana, // F8
    FullLatin,    // F9
    HalfLatin,    // F10
}
