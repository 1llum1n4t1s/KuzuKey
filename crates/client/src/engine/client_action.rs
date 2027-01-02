use super::{input_mode::InputMode, ipc_service::Wait};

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
    Reconvert(SelectedText),
    RestoreOriginal,
    Rewrite(SelectedText),
    SelectRewrite(SetSelectionType),
    RequestRewrite,
    AcceptRewrite,
    TypeAfterSelection(String),

    AppendText(String),
    Resend(Wait),
    InsertText(String),
    RemoveText,
    CancelText,
    ShowReading,
    ShrinkText(String),
    CommitAndType(String),

    SetTextWithType(SetTextType),
    CycleKana,
    CommitHead,
    CommitChar { last: bool },
    CloseList,
    ForgetCandidate,
    ForgetRow(i32),

    MoveCursor(i32),
    EditClauses(ClauseEdit),
    SetSelection(SetSelectionType),

    SetIMEMode(InputMode),
}

impl ClientAction {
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

    pub fn starts_input(&self) -> bool {
        matches!(
            self,
            ClientAction::StartComposition
                | ClientAction::Reconvert(_)
                | ClientAction::CommitAndType(_)
                | ClientAction::Resend(_)
        )
    }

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

#[derive(Debug, Clone, PartialEq)]
pub enum ClauseEdit {
    Start,
    Focus(i32),
    Resize(i32),
    Next,
    Previous,
    Choose(i32),
    SetText(String),
    Decide,
    Revert,
    DeleteChar,
    DeleteClause,
    Insert(String),
    Page(i32),
    Cancel,
}

impl ClauseEdit {
    pub fn keeps_list_open(&self) -> bool {
        matches!(
            self,
            ClauseEdit::Focus(_) | ClauseEdit::Resize(_) | ClauseEdit::Decide
        )
    }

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
