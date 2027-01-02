use crate::{
    engine::user_action::UserAction,
    extension::VKeyExt as _,
    tsf::factory::{TextServiceFactory, TextServiceFactory_Impl},
};

use super::{
    candidate_page::{column_index, current_page, index_for_number},
    client_action::{ClauseEdit, ClientAction, SelectedText, SetSelectionType, SetTextType},
    full_width::to_fullwidth,
    input_mode::InputMode,
    ipc_service::{
        candidates_from, close_candidate_window, is_disconnected, is_timeout, Candidates,
        IPCService,
    },
    keymap::{self, Mapped, Modifiers, Template},
    pending::{self, Pending},
    rewrite,
    state::IMEState,
    text_util::{form_text, to_katakana},
    user_action::{Function, Navigation},
};
use windows::Win32::{
    Foundation::WPARAM,
    UI::{
        Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_PACKET, VK_RETURN, VK_SHIFT},
        TextServices::{ITfComposition, ITfCompositionSink_Impl, ITfContext},
    },
};

use anyhow::{Context, Result};
use shared::proto::{edit_clauses_request::Action as ClauseAction, Clause, EditClausesResponse};
use std::collections::VecDeque;
use unicode_segmentation::UnicodeSegmentation;

const TO_END: i32 = i32::MAX;

#[derive(Default, Clone, PartialEq, Debug)]
pub enum CompositionState {
    #[default]
    None,
    Composing,
    Previewing,
    Converting,
    Rewriting,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Reconversion {
    Whole(SelectedText),
    Partial,
}

#[derive(Default, Clone, Debug)]
pub struct Composition {
    pub preview: String,
    pub suffix: String,
    pub raw_input: String,
    pub raw_hiragana: String,

    pub corresponding_count: i32,

    pub selection_index: i32,
    pub candidates: Candidates,

    pub manual_conversion: bool,
    pub text_overridden: bool,
    pub after_cursor: String,
    pub clause_list_open: bool,
    pub expanded: bool,
    pub unfocused: bool,
    pub clauses: Vec<Clause>,
    pub focus: usize,
    pub caret: i32,
    pub following: String,
    pub private_input: bool,

    pub state: CompositionState,
    pub tip_composition: Option<ITfComposition>,
    pub starting: bool,
    pub reconversion: Option<Reconversion>,
    pub list_above: bool,
    pub rewrite_target: Option<rewrite::Target>,
    pub rewrite: rewrite::Session,
    pub pending: Option<Pending>,
}

impl Composition {
    pub(crate) fn clear_input(&mut self) {
        *self = Composition {
            tip_composition: self.tip_composition.take(),
            ..Composition::default()
        };
    }
}

fn lost_by_append(previous: &str, response_input: &str, sent: &str) -> bool {
    !previous.is_empty() && response_input.chars().count() <= sent.chars().count()
}

fn lost_reading(previous: &str, min: usize, response: &str) -> bool {
    previous.chars().count() >= min && response.is_empty()
}

fn number_key(
    composition: &Composition,
    number: i8,
) -> Option<(CompositionState, Vec<ClientAction>)> {
    let candidates = &composition.candidates;
    if composition.state != CompositionState::Previewing
        || composition.text_overridden
        || candidates.texts.is_empty()
    {
        return None;
    }

    let selection = usize::try_from(composition.selection_index).unwrap_or(0);
    let index = index_for_number(
        selection,
        usize::try_from(number).unwrap_or(0),
        candidates.texts.len(),
    )?;

    let select = ClientAction::SetSelection(SetSelectionType::Number(index as i32));
    Some(
        if candidates
            .sub_texts
            .get(index)
            .is_none_or(|sub_text| sub_text.is_empty())
        {
            (
                CompositionState::None,
                vec![select, ClientAction::EndComposition],
            )
        } else {
            (
                CompositionState::Composing,
                vec![select, ClientAction::ShrinkText("".to_string())],
            )
        },
    )
}

pub fn switch_mode(mode: InputMode, composing: bool) -> Vec<ClientAction> {
    let mut actions = vec![ClientAction::SetIMEMode(mode)];
    if composing {
        actions.insert(0, ClientAction::EndComposition);
    }
    actions
}

fn committed_text(preview: &str, suffix: &str, overridden: bool, clauses: &[Clause]) -> String {
    if suffix.is_empty() && (!overridden || !clauses.is_empty()) {
        preview.to_string()
    } else {
        String::new()
    }
}

fn commit_decided_head(
    response: &mut EditClausesResponse,
    mut commit_first: impl FnMut() -> Result<EditClausesResponse>,
) -> Result<String> {
    let mut committed = String::new();
    while let [first, _, ..] = response.clauses.as_slice() {
        if !first.decided {
            break;
        }
        let next = match commit_first() {
            Ok(next) => next,
            Err(error) if is_timeout(&error) => return Err(error),
            Err(error) => {
                tracing::warn!("Failed to commit the decided clause: {error:?}");
                break;
            }
        };
        if next.clauses.len() + 1 != response.clauses.len() {
            break;
        }
        committed.push_str(&first.text);
        *response = next;
    }
    Ok(committed)
}

fn decides_all(clauses: &[Clause], focus: usize) -> bool {
    clauses
        .iter()
        .enumerate()
        .all(|(index, clause)| index == focus || clause.decided)
}

fn clause_spans(clauses: &[Clause]) -> (Vec<String>, Vec<bool>) {
    clauses
        .iter()
        .map(|clause| (clause.text.clone(), clause.decided))
        .unzip()
}

pub(super) fn typed(mode: &InputMode, text: &str) -> String {
    match mode {
        InputMode::Kana => to_fullwidth(text, false),
        InputMode::Latin => text.to_string(),
    }
}

fn with_shown_digits(keys: &str, shown: &str) -> String {
    let is_digit = |c: &char| matches!(c, '0'..='9' | '０'..='９');
    let digits: Vec<char> = shown.chars().filter(is_digit).collect();
    if keys.chars().filter(is_digit).count() != digits.len() {
        return keys.to_string();
    }
    let mut digits = digits.into_iter();
    keys.chars()
        .map(|c| {
            if is_digit(&c) {
                digits.next().unwrap_or(c)
            } else {
                c
            }
        })
        .collect()
}

fn step_selection(current: i32, step: i32, count: usize) -> i32 {
    let count = i32::try_from(count).unwrap_or(i32::MAX);
    if count <= 0 {
        return 0;
    }
    current.saturating_add(step).rem_euclid(count)
}

pub(super) fn digit_text(number: i8, wide: bool) -> String {
    u32::try_from(number)
        .ok()
        .filter(|_| wide)
        .and_then(|number| char::from_u32(u32::from('０') + number))
        .map_or_else(|| format!("{number}"), String::from)
}

fn set_text_type(key: Function) -> SetTextType {
    match key {
        Function::Six => SetTextType::Hiragana,
        Function::Seven => SetTextType::Katakana,
        Function::Eight => SetTextType::HalfKatakana,
        Function::Nine => SetTextType::FullLatin,
        Function::Ten => SetTextType::HalfLatin,
    }
}

fn next_kana(text: &str, replaced: bool, reading: &str) -> SetTextType {
    if replaced && text == to_katakana(reading) {
        SetTextType::HalfKatakana
    } else if text == reading {
        SetTextType::Katakana
    } else {
        SetTextType::Hiragana
    }
}

fn shown_text(candidates: &Candidates, manual: bool) -> (String, String) {
    if manual {
        (candidates.hiragana.clone(), String::new())
    } else {
        let live = candidates.live_index();
        (
            candidates.texts.get(live).cloned().unwrap_or_default(),
            candidates.sub_texts.get(live).cloned().unwrap_or_default(),
        )
    }
}

fn live_selection(candidates: &Candidates) -> (i32, i32) {
    let live = candidates.live_index();
    (
        i32::try_from(live).unwrap_or(0),
        candidates
            .corresponding_count
            .get(live)
            .copied()
            .unwrap_or(0),
    )
}

fn selection_after_removal(selection: i32, removed: std::ops::Range<i32>, count: usize) -> i32 {
    let last = i32::try_from(count).unwrap_or(i32::MAX).saturating_sub(1);
    let moved = if selection >= removed.end {
        selection - (removed.end - removed.start)
    } else {
        selection.min(removed.start)
    };
    moved.min(last).max(0)
}

struct KeyContext {
    template: Template,
    shift: bool,
    ctrl: bool,
    wide_digit: bool,
    selection: Option<SelectedText>,
}

fn move_column(composition: &Composition, step: i32) -> Option<Vec<ClientAction>> {
    if !composition.expanded {
        return None;
    }
    let total = composition.candidates.texts.len();
    let selection = usize::try_from(composition.selection_index).unwrap_or(0);
    let index = column_index(selection, step, total) as i32;
    match composition.state {
        CompositionState::Previewing => Some(vec![ClientAction::SetSelection(
            SetSelectionType::Number(index),
        )]),
        CompositionState::Converting => {
            Some(vec![ClientAction::EditClauses(ClauseEdit::Page(index))])
        }
        CompositionState::None | CompositionState::Composing | CompositionState::Rewriting => None,
    }
}

fn decide_rewriting(
    composition: &Composition,
    action: UserAction,
    key: &KeyContext,
) -> Option<(Vec<ClientAction>, CompositionState)> {
    let stay = |actions| Some((actions, CompositionState::Rewriting));
    let select = |selection| stay(vec![ClientAction::SelectRewrite(selection)]);
    let type_after = |text: String| {
        Some((
            vec![ClientAction::TypeAfterSelection(text)],
            CompositionState::Composing,
        ))
    };
    match action {
        UserAction::Tab if key.shift => select(SetSelectionType::Up),
        UserAction::Space
        | UserAction::Tab
        | UserAction::Navigation(Navigation::Down)
        | UserAction::EndOrNext => select(SetSelectionType::Down),
        UserAction::Navigation(Navigation::Up)
        | UserAction::HeadOrPrevious
        | UserAction::SpaceOrPrevious => select(SetSelectionType::Up),
        UserAction::Number(number) => {
            let index = (1..=composition.candidates.texts.len())
                .position(|row| usize::try_from(number) == Ok(row));
            match index {
                Some(index) => stay(vec![
                    ClientAction::SelectRewrite(SetSelectionType::Number(index as i32)),
                    ClientAction::RequestRewrite,
                ]),
                None => type_after(digit_text(number, key.wide_digit)),
            }
        }
        UserAction::Input(char) => type_after(char.to_string()),
        UserAction::Enter | UserAction::CommitClause | UserAction::EndOrCommitFirst => {
            let session = &composition.rewrite;
            if session.text(composition.selection_index).is_none() {
                stay(vec![ClientAction::RequestRewrite])
            } else if session.is_settling() {
                stay(vec![])
            } else {
                Some((
                    vec![ClientAction::AcceptRewrite, ClientAction::EndComposition],
                    CompositionState::None,
                ))
            }
        }
        UserAction::Escape | UserAction::Revert | UserAction::Backspace => Some((
            vec![ClientAction::RestoreOriginal, ClientAction::EndComposition],
            CompositionState::None,
        )),
        UserAction::ToggleInputMode => {
            Some((switch_mode(InputMode::Latin, true), CompositionState::None))
        }
        UserAction::Unknown => None,
        _ => stay(vec![]),
    }
}

fn replaces_selection(key: usize, ctrl: bool) -> bool {
    let key = key & 0xFFFF;
    key == usize::from(VK_PACKET.0) || (ctrl && key == usize::from(VK_RETURN.0))
}

fn expands_at(index: i32) -> bool {
    usize::try_from(index).is_ok_and(|index| current_page(index) > 0)
}

fn decide(
    composition: &Composition,
    mode: &InputMode,
    action: UserAction,
    key: &KeyContext,
) -> Option<(Vec<ClientAction>, CompositionState)> {
    if composition.state == CompositionState::Rewriting {
        return decide_rewriting(composition, action, key);
    }
    let atok = key.template == Template::Atok;
    let ms = key.template == Template::MsIme;
    let mozc = key.template == Template::Mozc;
    let composing = composition.state != CompositionState::None;
    let wide_digit = key.wide_digit;
    let digit = |number: i8| digit_text(number, wide_digit);
    let inside = !composition.after_cursor.is_empty();
    let last_one = composition.raw_hiragana.chars().count() == 1;
    let discard = || {
        (
            CompositionState::None,
            vec![ClientAction::CancelText, ClientAction::EndComposition],
        )
    };
    let escape = || {
        if composition.reconversion.is_some() {
            (
                CompositionState::None,
                vec![ClientAction::RestoreOriginal, ClientAction::EndComposition],
            )
        } else {
            discard()
        }
    };
    let at_end = |action: ClientAction| {
        if inside {
            vec![ClientAction::MoveCursor(TO_END), action]
        } else {
            vec![action]
        }
    };
    let open_list = |selection: SetSelectionType| {
        let selection = if inside
            || composition.manual_conversion
            || matches!(selection, SetSelectionType::Down)
        {
            SetSelectionType::Number(0)
        } else {
            selection
        };
        (
            CompositionState::Previewing,
            at_end(ClientAction::SetSelection(selection)),
        )
    };

    let commit_and_type = |text: String| {
        (
            CompositionState::Composing,
            vec![ClientAction::CommitAndType(text)],
        )
    };

    let enter = || {
        if composition.suffix.is_empty() || composition.text_overridden {
            (CompositionState::None, vec![ClientAction::EndComposition])
        } else {
            (
                CompositionState::Composing,
                vec![ClientAction::ShrinkText("".to_string())],
            )
        }
    };
    let commit_head = || (CompositionState::Composing, vec![ClientAction::CommitHead]);
    let show_reading = || (CompositionState::Composing, vec![ClientAction::ShowReading]);

    let selecting_list = composition.state == CompositionState::Previewing
        || (composition.state == CompositionState::Converting && composition.clause_list_open);
    let action = match action {
        UserAction::Navigation(Navigation::Up) if mozc && key.shift && selecting_list => {
            UserAction::Paging(false)
        }
        UserAction::Navigation(Navigation::Down) if mozc && key.shift && selecting_list => {
            UserAction::Paging(true)
        }
        action => action,
    };

    if let (true, UserAction::Paging(down)) = (composing, &action) {
        let down = *down;
        let selection = usize::try_from(composition.selection_index).unwrap_or(0);
        let count = composition.candidates.texts.len();
        let page = |selection: usize| {
            let size = shared::CANDIDATE_PAGE_SIZE;
            let start = selection / size * size;
            let next = if down {
                start.saturating_add(size)
            } else {
                start.saturating_sub(size)
            };
            (if next < count { next } else { start }) as i32
        };
        let (transition, actions) = match composition.state {
            CompositionState::Composing if mozc => (CompositionState::Composing, vec![]),
            CompositionState::Composing => {
                (CompositionState::None, vec![ClientAction::EndComposition])
            }
            CompositionState::Converting if atok => (
                CompositionState::Converting,
                vec![ClientAction::CommitChar { last: !down }],
            ),
            CompositionState::Converting if composition.clause_list_open => (
                CompositionState::Converting,
                vec![ClientAction::EditClauses(ClauseEdit::Page(page(selection)))],
            ),
            CompositionState::Previewing if !atok && !composition.text_overridden && count > 0 => (
                CompositionState::Previewing,
                vec![ClientAction::SetSelection(SetSelectionType::Number(page(
                    selection,
                )))],
            ),
            _ => (composition.state.clone(), vec![]),
        };
        return Some((actions, transition));
    }

    if composing && action == UserAction::ToggleInputMode {
        return Some((switch_mode(InputMode::Latin, true), CompositionState::None));
    }

    let action = match action {
        UserAction::HeadOrPrevious if composition.state == CompositionState::Composing => {
            UserAction::Home
        }
        UserAction::HeadOrPrevious => UserAction::Navigation(Navigation::Up),
        UserAction::SpaceOrPrevious if composition.state == CompositionState::Composing => {
            UserAction::Space
        }
        UserAction::SpaceOrPrevious => UserAction::Navigation(Navigation::Up),
        UserAction::EndOrNext | UserAction::EndOrCommitFirst
            if composition.state == CompositionState::Composing =>
        {
            UserAction::End
        }
        UserAction::EndOrNext => UserAction::Navigation(Navigation::Down),
        UserAction::Delete if mozc && composition.state != CompositionState::Composing => {
            UserAction::Escape
        }
        UserAction::ForgetCandidate if composition.state != CompositionState::Composing => {
            UserAction::Delete
        }
        UserAction::CtrlArrow(direction)
            if composition.state == CompositionState::Converting
                || (composition.state == CompositionState::Previewing
                    && !composition.text_overridden) =>
        {
            UserAction::Navigation(direction)
        }
        UserAction::CtrlArrow(Navigation::Left) => UserAction::Home,
        UserAction::CtrlArrow(_) => UserAction::End,
        action => action,
    };

    let action = if action == UserAction::Tab && key.shift && selecting_list {
        UserAction::Navigation(Navigation::Up)
    } else {
        action
    };

    if let UserAction::Navigation(direction @ (Navigation::Left | Navigation::Right)) = &action {
        let step = if *direction == Navigation::Left {
            -1
        } else {
            1
        };
        if !key.shift && !key.ctrl {
            if let Some(actions) = move_column(composition, step) {
                return Some((actions, composition.state.clone()));
            }
        }
    }

    let edge = match action {
        UserAction::Home if ms && !key.shift => Some(0),
        UserAction::End if ms && !key.shift => {
            let last = composition.candidates.texts.len().saturating_sub(1);
            Some(i32::try_from(last).unwrap_or(i32::MAX))
        }
        _ => None,
    };
    if let Some(index) = edge {
        let select = match composition.state {
            CompositionState::Previewing if !composition.text_overridden => {
                Some(ClientAction::SetSelection(SetSelectionType::Number(index)))
            }
            CompositionState::Converting
                if !composition.unfocused && composition.clause_list_open =>
            {
                Some(ClientAction::EditClauses(ClauseEdit::Page(index)))
            }
            _ => None,
        };
        if let Some(select) = select {
            return Some((vec![select], composition.state.clone()));
        }
    }

    let clause_arrow = |direction: &Navigation| {
        let step = if *direction == Navigation::Left {
            -1
        } else {
            1
        };
        if key.shift != atok {
            ClauseEdit::Resize(step)
        } else {
            ClauseEdit::Focus(step)
        }
    };

    let resegment = |edit: ClauseEdit| {
        (
            CompositionState::Converting,
            vec![
                ClientAction::EditClauses(ClauseEdit::Start),
                ClientAction::EditClauses(edit),
            ],
        )
    };

    let (transition, actions) = match composition.state {
        CompositionState::None => match action {
            UserAction::Input(char) if *mode == InputMode::Kana => (
                CompositionState::Composing,
                vec![
                    ClientAction::StartComposition,
                    ClientAction::AppendText(char.to_string()),
                ],
            ),
            UserAction::Number(number) if *mode == InputMode::Kana => (
                CompositionState::Composing,
                vec![
                    ClientAction::StartComposition,
                    ClientAction::AppendText(digit(number)),
                ],
            ),
            UserAction::ToggleInputMode => (
                CompositionState::None,
                switch_mode(
                    match mode {
                        InputMode::Kana => InputMode::Latin,
                        InputMode::Latin => InputMode::Kana,
                    },
                    false,
                ),
            ),
            UserAction::Reconvert => (
                CompositionState::Converting,
                vec![ClientAction::Reconvert(key.selection.clone()?)],
            ),
            UserAction::Rewrite => (
                CompositionState::Rewriting,
                vec![ClientAction::Rewrite(key.selection.clone()?)],
            ),
            _ => {
                return None;
            }
        },
        CompositionState::Rewriting => return None,
        CompositionState::Composing => match action {
            UserAction::Input(char) => (
                CompositionState::Composing,
                vec![ClientAction::AppendText(char.to_string())],
            ),
            UserAction::Number(number) => (
                CompositionState::Composing,
                vec![ClientAction::AppendText(digit(number))],
            ),
            UserAction::Backspace if last_one && !inside => discard(),
            UserAction::Backspace => (CompositionState::Composing, vec![ClientAction::RemoveText]),
            UserAction::Delete if !inside => (CompositionState::Composing, vec![]),
            UserAction::Delete if last_one => discard(),
            UserAction::Delete => (
                CompositionState::Composing,
                vec![ClientAction::MoveCursor(1), ClientAction::RemoveText],
            ),
            UserAction::Home => (
                CompositionState::Composing,
                vec![ClientAction::MoveCursor(i32::MIN)],
            ),
            UserAction::End => (
                CompositionState::Composing,
                vec![ClientAction::MoveCursor(TO_END)],
            ),
            UserAction::Enter => enter(),
            UserAction::Escape => escape(),
            UserAction::CommitClause if atok => commit_head(),
            UserAction::CommitClause => enter(),
            UserAction::Navigation(Navigation::Down) if atok => commit_head(),
            UserAction::Resize(step) => (
                CompositionState::Composing,
                vec![ClientAction::MoveCursor(step)],
            ),
            UserAction::Revert | UserAction::ForgetCandidate => {
                (CompositionState::Composing, vec![])
            }
            UserAction::Navigation(direction) => match direction {
                Navigation::Right => (
                    CompositionState::Composing,
                    vec![ClientAction::MoveCursor(1)],
                ),
                Navigation::Left => (
                    CompositionState::Composing,
                    vec![ClientAction::MoveCursor(-1)],
                ),
                Navigation::Up => open_list(SetSelectionType::Up),
                Navigation::Down => open_list(SetSelectionType::Down),
            },
            UserAction::Tab => open_list(SetSelectionType::Down),
            UserAction::Space => (
                CompositionState::Converting,
                vec![ClientAction::EditClauses(ClauseEdit::Start)],
            ),
            UserAction::Function(key) => (
                CompositionState::Previewing,
                at_end(ClientAction::SetTextWithType(set_text_type(key))),
            ),
            UserAction::CycleKana => (
                CompositionState::Previewing,
                at_end(ClientAction::CycleKana),
            ),
            _ => {
                return None;
            }
        },
        CompositionState::Previewing => match action {
            UserAction::Input(char) if composition.text_overridden => {
                commit_and_type(char.to_string())
            }
            UserAction::Number(number) if composition.text_overridden => {
                commit_and_type(digit(number))
            }
            UserAction::Input(char) => (
                CompositionState::Composing,
                vec![ClientAction::ShrinkText(char.to_string())],
            ),
            UserAction::Number(number) => match number_key(composition, number) {
                Some(result) => result,
                None => (
                    CompositionState::Composing,
                    vec![ClientAction::ShrinkText(digit(number))],
                ),
            },
            UserAction::Backspace if atok || mozc => show_reading(),
            UserAction::Backspace if last_one => discard(),
            UserAction::Backspace => (CompositionState::Composing, vec![ClientAction::RemoveText]),
            UserAction::Navigation(direction @ (Navigation::Left | Navigation::Right))
                if !composition.text_overridden =>
            {
                resegment(clause_arrow(&direction))
            }
            UserAction::Resize(step) if !composition.text_overridden => {
                resegment(ClauseEdit::Resize(step))
            }
            UserAction::Home if (key.ctrl || mozc) && !composition.text_overridden => {
                resegment(ClauseEdit::Focus(i32::MIN))
            }
            UserAction::End if (key.ctrl || mozc) && !composition.text_overridden => {
                resegment(ClauseEdit::Focus(i32::MAX))
            }
            UserAction::Delete if !composition.text_overridden => (
                CompositionState::Previewing,
                vec![ClientAction::ForgetCandidate],
            ),
            UserAction::Delete | UserAction::End => (CompositionState::Previewing, vec![]),
            UserAction::Home if !composition.text_overridden => {
                (CompositionState::Previewing, vec![])
            }
            UserAction::Resize(step) if step > 0 => (CompositionState::Previewing, vec![]),
            UserAction::Resize(step) => (
                CompositionState::Composing,
                vec![ClientAction::MoveCursor(step)],
            ),
            UserAction::Home => (
                CompositionState::Composing,
                vec![ClientAction::MoveCursor(i32::MIN)],
            ),
            UserAction::Enter | UserAction::CommitClause | UserAction::EndOrCommitFirst => enter(),
            UserAction::Escape if atok => escape(),
            UserAction::Escape | UserAction::Revert => show_reading(),
            UserAction::Navigation(direction) => match direction {
                Navigation::Right => (CompositionState::Previewing, vec![]),
                Navigation::Left => (
                    CompositionState::Composing,
                    vec![ClientAction::MoveCursor(-1)],
                ),
                Navigation::Up => (
                    CompositionState::Previewing,
                    vec![ClientAction::SetSelection(SetSelectionType::Up)],
                ),
                Navigation::Down => (
                    CompositionState::Previewing,
                    vec![ClientAction::SetSelection(SetSelectionType::Down)],
                ),
            },
            UserAction::Space | UserAction::Tab => (
                CompositionState::Previewing,
                vec![ClientAction::SetSelection(SetSelectionType::Down)],
            ),
            UserAction::Function(key) => (
                CompositionState::Previewing,
                vec![ClientAction::SetTextWithType(set_text_type(key))],
            ),
            UserAction::CycleKana => (CompositionState::Previewing, vec![ClientAction::CycleKana]),
            _ => {
                return None;
            }
        },
        CompositionState::Converting => {
            let edit = |edit: ClauseEdit| {
                (
                    CompositionState::Converting,
                    vec![ClientAction::EditClauses(edit)],
                )
            };
            let commit_clause = || {
                if decides_all(&composition.clauses, composition.focus) {
                    (CompositionState::None, vec![ClientAction::EndComposition])
                } else {
                    edit(ClauseEdit::Decide)
                }
            };
            let revert = || {
                (
                    CompositionState::Composing,
                    vec![
                        ClientAction::EditClauses(ClauseEdit::Cancel),
                        ClientAction::ShowReading,
                    ],
                )
            };
            match action {
                UserAction::Escape | UserAction::Revert | UserAction::Backspace
                    if ms && composition.clause_list_open =>
                {
                    (CompositionState::Converting, vec![ClientAction::CloseList])
                }
                UserAction::Escape | UserAction::Revert if ms && !composition.unfocused => {
                    edit(ClauseEdit::Revert)
                }
                UserAction::Escape | UserAction::Revert if ms && composition.clauses.len() <= 1 => {
                    escape()
                }
                UserAction::Backspace if ms && composition.unfocused => {
                    edit(ClauseEdit::DeleteChar)
                }
                UserAction::Backspace if ms => (
                    CompositionState::Converting,
                    vec![
                        ClientAction::EditClauses(ClauseEdit::Focus(i32::MAX)),
                        ClientAction::EditClauses(ClauseEdit::DeleteChar),
                    ],
                ),
                UserAction::Input(char) if composition.unfocused && !mozc => {
                    edit(ClauseEdit::Insert(char.to_string()))
                }
                UserAction::Number(number) if composition.unfocused && !mozc => {
                    edit(ClauseEdit::Insert(digit(number)))
                }
                UserAction::Space | UserAction::Tab | UserAction::Navigation(Navigation::Down)
                    if composition.unfocused =>
                {
                    edit(ClauseEdit::Choose(0))
                }
                UserAction::Navigation(direction @ (Navigation::Left | Navigation::Right)) => {
                    edit(clause_arrow(&direction))
                }
                UserAction::Resize(step) => edit(ClauseEdit::Resize(step)),
                UserAction::Home => edit(ClauseEdit::Focus(i32::MIN)),
                UserAction::End => edit(ClauseEdit::Focus(i32::MAX)),
                UserAction::CommitClause => commit_clause(),
                UserAction::EndOrCommitFirst if composition.clauses.len() <= 1 => {
                    (CompositionState::None, vec![ClientAction::EndComposition])
                }
                UserAction::EndOrCommitFirst => (
                    CompositionState::Converting,
                    vec![
                        ClientAction::EditClauses(ClauseEdit::Focus(i32::MIN)),
                        ClientAction::EditClauses(ClauseEdit::Decide),
                    ],
                ),
                UserAction::Navigation(Navigation::Down)
                    if atok && !composition.clause_list_open =>
                {
                    commit_clause()
                }
                UserAction::Space | UserAction::Tab | UserAction::Navigation(Navigation::Down)
                    if !composition.clause_list_open && !composition.text_overridden =>
                {
                    edit(ClauseEdit::Page(composition.selection_index))
                }
                UserAction::Space | UserAction::Tab | UserAction::Navigation(Navigation::Down) => {
                    edit(ClauseEdit::Next)
                }
                UserAction::Navigation(Navigation::Up) => edit(ClauseEdit::Previous),
                UserAction::Number(number) => {
                    let index = composition
                        .clause_list_open
                        .then(|| {
                            index_for_number(
                                usize::try_from(composition.selection_index).unwrap_or(0),
                                usize::try_from(number).unwrap_or(0),
                                composition.candidates.texts.len(),
                            )
                        })
                        .flatten();
                    match index {
                        Some(index) => edit(ClauseEdit::Choose(index as i32)),
                        None => commit_and_type(digit(number)),
                    }
                }
                UserAction::Input(char) => commit_and_type(char.to_string()),
                UserAction::Enter => (CompositionState::None, vec![ClientAction::EndComposition]),
                UserAction::Escape if atok => escape(),
                UserAction::Escape | UserAction::Revert => revert(),
                UserAction::Backspace if atok || mozc => revert(),
                UserAction::Backspace if last_one => discard(),
                UserAction::Backspace => {
                    (CompositionState::Composing, vec![ClientAction::RemoveText])
                }
                UserAction::Function(key) => (
                    CompositionState::Converting,
                    vec![ClientAction::SetTextWithType(set_text_type(key))],
                ),
                UserAction::CycleKana => {
                    (CompositionState::Converting, vec![ClientAction::CycleKana])
                }
                UserAction::Delete if atok && key.shift => edit(ClauseEdit::DeleteClause),
                UserAction::Delete if composition.clause_list_open => (
                    CompositionState::Converting,
                    vec![ClientAction::ForgetCandidate],
                ),
                UserAction::Delete if !composition.unfocused && !composition.text_overridden => (
                    CompositionState::Converting,
                    vec![
                        ClientAction::EditClauses(ClauseEdit::Page(composition.selection_index)),
                        ClientAction::ForgetCandidate,
                    ],
                ),
                UserAction::Delete => (CompositionState::Converting, vec![]),
                _ => {
                    return None;
                }
            }
        }
    };

    Some((actions, transition))
}

impl ITfCompositionSink_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn OnCompositionTerminated(
        &self,
        ecwrite: u32,
        pcomposition: windows::core::Ref<ITfComposition>,
    ) -> Result<()> {
        tracing::debug!("OnCompositionTerminated");

        if !self.drop_terminated_composition(ecwrite, pcomposition.as_ref())? {
            return Ok(());
        }
        let actions = vec![ClientAction::EndComposition];
        self.handle_action(&actions, CompositionState::None)?;

        Ok(())
    }
}

#[derive(Debug)]
struct BeforeWrite;

impl std::fmt::Display for BeforeWrite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("before writing the document")
    }
}

fn passes_key_to_app(error: &anyhow::Error, composing: bool) -> bool {
    !composing
        && error.downcast_ref::<BeforeWrite>().is_some()
        && (is_disconnected(error) || is_timeout(error))
}

fn passes_timed_out_key(
    error: &anyhow::Error,
    composing: bool,
    actions: &[ClientAction],
    ended: bool,
) -> bool {
    passes_key_to_app(error, composing) || (ended && actions.iter().any(ClientAction::types_text))
}

fn lost_composition(transition: &CompositionState, has_tip: bool) -> bool {
    !has_tip
        && !matches!(
            transition,
            CompositionState::None | CompositionState::Rewriting
        )
}

fn key_without_server(
    rewriting: bool,
    in_input: bool,
) -> Option<(Vec<ClientAction>, CompositionState)> {
    let actions = if rewriting {
        vec![ClientAction::RestoreOriginal, ClientAction::EndComposition]
    } else if in_input {
        vec![ClientAction::EndComposition]
    } else {
        return None;
    };
    Some((actions, CompositionState::None))
}

#[derive(Debug, PartialEq)]
enum Offline {
    Ended,
    Abandoned,
    Fail,
}

fn run_without_server(
    actions: &[ClientAction],
    transition: &CompositionState,
    in_input: bool,
) -> Offline {
    if *transition != CompositionState::None || !in_input {
        Offline::Fail
    } else if actions.last() == Some(&ClientAction::EndComposition) {
        Offline::Ended
    } else {
        Offline::Abandoned
    }
}

pub(crate) fn swallows_failed_key(before: bool, after: bool) -> bool {
    before || after
}

pub(crate) fn warn_on_error<E: std::fmt::Debug>(action: &str, result: std::result::Result<(), E>) {
    if let Err(error) = result {
        tracing::warn!("Failed to {action}: {error:?}");
    }
}

impl TextServiceFactory {
    pub(crate) fn connected(&self) -> Option<IPCService> {
        let mode = || IMEState::get().ok().map(|state| state.input_mode.clone());
        let previous = mode();
        let ipc_service = IPCService::connected();
        if mode() != previous {
            warn_on_error("update the language bar", self.update_lang_bar());
        }
        ipc_service
    }

    #[tracing::instrument(skip(self))]
    pub fn process_key(
        &self,
        context: Option<&ITfContext>,
        wparam: WPARAM,
    ) -> Result<Option<(Vec<ClientAction>, CompositionState)>> {
        if context.is_none() {
            return Ok(None);
        };

        if self.is_pending() {
            return Ok(self
                .takes_pending_key(wparam)?
                .then(|| (vec![], CompositionState::Composing)));
        }

        let mut ipc_service = match self.connected() {
            Some(ipc_service) => Some(ipc_service),
            None => {
                let rewriting = self.is_rewriting();
                let in_input = self.in_input();
                let stored = if !rewriting && in_input {
                    IMEState::get()?.ipc_service.clone()
                } else {
                    None
                };
                match stored {
                    Some(ipc_service) => Some(ipc_service),
                    None if !rewriting && !in_input && self.can_start_pending() => None,
                    None => return Ok(key_without_server(rewriting, in_input)),
                }
            }
        };

        #[allow(clippy::let_and_return)]
        let (composition, mode) = {
            let text_service = self.borrow()?;
            let composition = text_service.borrow_composition()?.clone();
            let mode = IMEState::get()?.input_mode.clone();
            (composition, mode)
        };

        let modifiers = Modifiers {
            ctrl: VK_CONTROL.is_pressed(),
            shift: VK_SHIFT.is_pressed(),
            alt: VK_MENU.is_pressed(),
        };
        let composing = composition.state != CompositionState::None;
        let kana = mode == InputMode::Kana;
        let configurable = keymap::is_configurable(wparam.0, modifiers, composing, kana);
        let mut template = Template::MsIme;
        let mut mapped = keymap::ime_key(wparam.0);
        let mut wide_digit = false;
        let mut can_rewrite = false;
        if composing || configurable {
            let config = match ipc_service.as_mut() {
                Some(ipc_service) => super::settings::get(ipc_service),
                None => super::settings::last(),
            };
            can_rewrite = config.rewrite;
            let keys = config.keys;
            template = Template::of(&keys);
            wide_digit = kana && keymap::wide_digit(&keys, wparam.0);
            if configurable {
                mapped = keymap::map(&keys, wparam.0, modifiers, composing, kana);
            }
        }
        let action = match mapped {
            Some(Mapped::Action(action)) => action,
            Some(Mapped::ImeOn) if composing => {
                return Ok(Some((vec![], composition.state.clone())));
            }
            Some(Mapped::ImeOn) => {
                let actions = switch_mode(InputMode::Kana, false);
                return Ok(Some((actions, CompositionState::None)));
            }
            Some(Mapped::ImeOff) => {
                let actions = switch_mode(InputMode::Latin, composing);
                return Ok(Some((actions, CompositionState::None)));
            }
            Some(Mapped::WideSpace) => {
                let actions = vec![ClientAction::InsertText("\u{3000}".to_string())];
                return Ok(Some((actions, CompositionState::None)));
            }
            None if composing && keymap::keeps_from_app(wparam.0, modifiers) => {
                return Ok(Some((vec![], composition.state.clone())));
            }
            None if composition.state == CompositionState::Rewriting
                && replaces_selection(wparam.0, modifiers.ctrl) =>
            {
                return Ok(Some((vec![], CompositionState::Rewriting)));
            }
            None if modifiers.ctrl => return Ok(None),
            None => UserAction::try_from(wparam.0)?,
        };

        if action == UserAction::Rewrite && !can_rewrite {
            return Ok(None);
        }

        let selection = match action {
            UserAction::Reconvert if !composing => {
                context.and_then(|context| self.selected_text(context))
            }
            UserAction::Rewrite if !composing => {
                context.and_then(|context| self.selected_text_to_rewrite(context))
            }
            _ => None,
        };
        let key = KeyContext {
            template,
            shift: modifiers.shift,
            ctrl: modifiers.ctrl,
            wide_digit,
            selection,
        };
        let decided = decide(&composition, &mode, action, &key);
        Ok(decided.filter(|(actions, _)| {
            ipc_service.is_some()
                || pending::starts_typing(actions).is_some()
                || pending::switches_mode(actions).is_some()
        }))
    }

    #[tracing::instrument(skip(self))]
    pub fn handle_key(&self, context: Option<&ITfContext>, wparam: WPARAM) -> Result<bool> {
        if let Some(context) = context {
            self.borrow_mut()?.context = Some(context.clone());
        } else {
            return Ok(false);
        };

        self.apply_rewrite_updates();

        if self.is_pending() {
            if let Some(handled) = self.handle_pending_key(wparam)? {
                return Ok(handled);
            }
        }

        let Some((actions, transition)) = self.process_key(context, wparam)? else {
            return Ok(false);
        };
        if self.is_rewriting() && self.connected().is_none() {
            self.leave_rewrite();
            return Ok(true);
        }
        let composing = {
            let text_service = self.borrow()?;
            let composing = text_service.borrow_composition()?.state != CompositionState::None;
            composing
        };
        if !composing {
            if let Some(text) = pending::starts_typing(&actions) {
                if IMEState::get().is_ok_and(|state| state.ipc_service.is_none())
                    && self.connected().is_none()
                {
                    return Ok(self.start_pending(text));
                }
            }
            if let Some(mode) = pending::switches_mode(&actions) {
                if IMEState::get().is_ok_and(|state| state.ipc_service.is_none())
                    && self.connected().is_none()
                {
                    return self.switch_mode_while_slow(mode);
                }
            }
        }
        let result = self.handle_action(&actions, transition);
        self.settle_action(result, composing, &actions)
    }

    pub(crate) fn settle_action(
        &self,
        result: Result<()>,
        composing: bool,
        actions: &[ClientAction],
    ) -> Result<bool> {
        if let Err(error) = result {
            if is_timeout(&error) {
                if self.is_pending() {
                    return Ok(true);
                }
                let ended = !self.in_input();
                if let Some(text) = pending::typed_text(actions).filter(|_| ended) {
                    return Ok(self.start_pending(text));
                }
                return Ok(!passes_timed_out_key(&error, composing, actions, ended));
            }
            if !is_disconnected(&error) {
                return Err(error);
            }
            tracing::warn!("Lost the connection to the server: {error:?}");
            if !composing && !self.in_input() {
                IPCService::discard();
            }
            if passes_key_to_app(&error, composing) {
                self.end_candidate_ui_element();
                return Ok(false);
            }
            return Err(error);
        }

        Ok(true)
    }

    pub(crate) fn in_input(&self) -> bool {
        self.borrow()
            .and_then(|text_service| {
                let composition = text_service.borrow_composition()?;
                Ok(composition.state != CompositionState::None
                    || composition.tip_composition.is_some())
            })
            .unwrap_or(true)
    }

    pub(crate) fn discard_stuck_connection(&self) {
        if !self.in_input() {
            IPCService::discard_if_stuck();
        }
    }

    fn forget_target(&self, candidates: &Candidates) -> Option<shared::proto::CandidateChoice> {
        if !candidates.learned.contains(&true) {
            return None;
        }
        self.click_target(candidates.list_id())
    }

    fn refresh_candidates(
        &self,
        ipc_service: &mut IPCService,
        candidates: &Candidates,
        selection_index: i32,
    ) {
        warn_on_error(
            "show the candidates",
            ipc_service
                .set_candidates(candidates, self.forget_target(candidates))
                .and_then(|()| ipc_service.set_selection(-1)),
        );
        self.candidate_ui_update(&candidates.texts, selection_index);
    }

    pub(crate) fn abandon_input(&self, ipc_service: Option<&mut IPCService>) {
        let closed = self.candidate_ui_close();
        warn_on_error("end the composition", self.end_composition());
        warn_on_error("close the candidate list", closed);
        let cleared = self.borrow().and_then(|text_service| {
            text_service.borrow_mut_composition()?.clear_input();
            Ok(())
        });
        warn_on_error("clear the input", cleared);
        if let Some(ipc_service) = ipc_service {
            warn_on_error("clear the candidates", ipc_service.clear_candidates());
        }
    }

    fn end_lost_input(&self, ipc_service: &mut IPCService, preview: &str) {
        self.abandon_input(Some(ipc_service));
        warn_on_error(
            "clear the text",
            ipc_service.clear_text(String::new(), 0, !preview.is_empty()),
        );
    }

    fn show_input(
        &self,
        ipc_service: &mut IPCService,
        candidates: &Candidates,
        manual: bool,
        reopen: bool,
    ) -> Result<(String, String)> {
        if !candidates.after_cursor.is_empty() {
            let before = candidates
                .hiragana
                .strip_suffix(&candidates.after_cursor)
                .unwrap_or(&candidates.hiragana);
            let caret = before.encode_utf16().count() as i32;
            self.set_reading(&candidates.hiragana, caret)?;
            warn_on_error("close the candidate list", self.candidate_ui_close());
            warn_on_error("clear the selection", ipc_service.set_selection(-1));
            return Ok((candidates.hiragana.clone(), String::new()));
        }

        let (text, sub_text) = shown_text(candidates, manual);
        self.set_text(&text, &sub_text)?;
        if reopen {
            warn_on_error(
                "open the candidate list",
                self.candidate_ui_open(&candidates.texts, live_selection(candidates).0),
            );
        }
        self.refresh_candidates(ipc_service, candidates, live_selection(candidates).0);
        Ok((text, sub_text))
    }

    fn begin_reconversion(
        &self,
        ipc_service: &mut IPCService,
        original: &SelectedText,
    ) -> Result<Option<(Vec<Clause>, Candidates)>> {
        ipc_service.clear_text(String::new(), 0, false)?;
        let response = ipc_service.reconvert(original.0.clone())?;
        let texts: Vec<String> = response
            .clauses
            .iter()
            .map(|clause| clause.text.clone())
            .collect();
        if texts.is_empty() {
            return Ok(None);
        }
        anyhow::ensure!(
            texts.concat() == original.0 && response.focus == 0 && response.selection == 0,
            "The reconversion does not match the selection"
        );
        let mut candidates = candidates_from(response.composing_text)?;
        anyhow::ensure!(!candidates.hiragana.is_empty(), "The reading is empty");
        candidates.set_clause_candidates(
            response.candidates,
            response.learned,
            response.notes,
            response
                .clauses
                .first()
                .map_or("", |clause| clause.reading.as_str()),
        );
        self.start_clauses_over(&original.0, &texts, 0)?;
        Ok(Some((response.clauses, candidates)))
    }

    fn switch_to_kana(&self, mode: &InputMode) {
        if *mode != InputMode::Latin {
            return;
        }
        if let Ok(mut ime_state) = IMEState::get() {
            ime_state.input_mode = InputMode::Kana;
            ime_state.initial_mode_applied = true;
        }
        warn_on_error("update the language bar", self.update_lang_bar());
    }

    fn mark_partially_committed(&self, reconversion: &mut Option<Reconversion>) -> Result<()> {
        if reconversion.is_some() {
            *reconversion = Some(Reconversion::Partial);
            let text_service = self.borrow()?;
            text_service.borrow_mut_composition()?.reconversion = reconversion.clone();
        }
        Ok(())
    }

    #[tracing::instrument(skip(self))]
    pub fn handle_action(
        &self,
        actions: &[ClientAction],
        transition: CompositionState,
    ) -> Result<()> {
        let busy = self.busy();
        let ending = transition == CompositionState::None;
        let result = self.run_actions(actions, transition);
        if result.is_ok() {
            if let Ok(mut state) = IMEState::get() {
                let stuck = state.ipc_service.as_ref().is_some_and(IPCService::is_stuck);
                if !stuck && actions.iter().any(ClientAction::types_text) {
                    state.slow = None;
                }
            }
        }
        if let Err(error) = &result {
            let timed_out = is_timeout(error);
            if timed_out {
                if matches!(actions, [ClientAction::Resend(_)]) {
                    tracing::debug!("The server is still slow: {error:?}");
                } else {
                    tracing::warn!("The server or the ui did not respond: {error:?}");
                }
                if let Ok(mut state) = IMEState::get() {
                    state.mark_slow(std::time::Instant::now());
                }
            }
            if timed_out && self.keep_pending(actions) {
                drop(busy);
                return result;
            }
            if timed_out || (ending && self.in_input()) {
                let mut ipc_service = IMEState::get()
                    .ok()
                    .and_then(|state| state.ipc_service.clone());
                self.abandon_input(ipc_service.as_mut());
            }
            if !self.in_input() {
                if let Ok(text_service) = self.borrow() {
                    if let Ok(mut composition) = text_service.borrow_mut_composition() {
                        composition.starting = false;
                    }
                }
            }
        }
        self.discard_stuck_connection();
        self.drop_finished_rewrite();
        drop(busy);
        result
    }

    fn keep_pending(&self, actions: &[ClientAction]) -> bool {
        if matches!(actions, [ClientAction::Resend(_)]) {
            return self.is_pending();
        }
        let pending = self.borrow().ok().and_then(|text_service| {
            let composition = text_service.borrow_composition().ok()?;
            let mode = IMEState::get().ok()?.input_mode.clone();
            pending::continues_typing(&composition, &mode, actions)
        });
        let Some(pending) = pending else {
            return false;
        };
        let shown = self.set_text(&pending.text(), "");
        let kept = shown.and_then(|()| self.store_pending(pending));
        let ok = kept.is_ok();
        warn_on_error("keep the typed text", kept);
        ok
    }

    fn run_actions(&self, actions: &[ClientAction], transition: CompositionState) -> Result<()> {
        let mut ipc_service = match self.connected() {
            Some(ipc_service) => ipc_service,
            None => {
                let stored = IMEState::get()?.ipc_service.clone();
                match stored {
                    Some(ipc_service) => ipc_service,
                    None => {
                        let offline = run_without_server(actions, &transition, self.in_input());
                        if offline != Offline::Fail {
                            self.abandon_input(None);
                            warn_on_error("close the candidate window", close_candidate_window());
                        }
                        if offline == Offline::Ended {
                            return Ok(());
                        }
                        anyhow::bail!("ipc_service is None");
                    }
                }
            }
        };
        #[allow(clippy::let_and_return)]
        let (composition, mode) = {
            let text_service = self.borrow()?;
            let composition = text_service.borrow_composition()?.clone();
            let mode = IMEState::get()?.input_mode.clone();
            (composition, mode)
        };

        let mut preview = composition.preview.clone();
        let mut suffix = composition.suffix.clone();
        let mut raw_input = composition.raw_input.clone();
        let mut raw_hiragana = composition.raw_hiragana.clone();
        let mut corresponding_count = composition.corresponding_count;
        let mut candidates = composition.candidates.clone();
        let mut selection_index = composition.selection_index;
        let mut manual = composition.manual_conversion;
        let mut overridden = composition.text_overridden;
        let mut after_cursor = composition.after_cursor.clone();
        let mut clause_list_open = composition.clause_list_open;
        let mut clauses = composition.clauses.clone();
        let mut unfocused = composition.unfocused;
        let mut focus = composition.focus;
        let mut reconversion = composition.reconversion.clone();
        let mut transition = transition;
        let selecting = actions.iter().all(ClientAction::keeps_expanded_list);
        let mut expanded = composition.expanded && selecting;

        if let [ClientAction::Resend(wait)] = actions {
            ipc_service.catch_up(*wait)?;
        }
        if actions.iter().any(ClientAction::uses_context)
            && (actions.iter().any(ClientAction::starts_input)
                || !super::settings::get(&mut ipc_service).context_at_start)
        {
            self.update_context().context(BeforeWrite)?;
        }

        let mut started = false;
        let mut queue: VecDeque<ClientAction> = actions.iter().cloned().collect();
        while let Some(action) = queue.pop_front() {
            match &action {
                ClientAction::StartComposition => {
                    ipc_service
                        .clear_text(String::new(), 0, false)
                        .context(BeforeWrite)?;
                    self.start_composition()?;
                    let context = self.borrow()?.context::<ITfContext>()?;
                    if let Err(error) = self.update_pos_at_selection(context) {
                        tracing::warn!("Failed to locate the selection: {error:?}");
                    }
                    started = true;
                    manual = !super::settings::get(&mut ipc_service).live_conversion;
                    overridden = false;
                    reconversion = None;
                    self.candidate_ui_open(&[], 0).context(BeforeWrite)?;
                }
                ClientAction::Rewrite(original) => {
                    let translate_to = super::settings::get(&mut ipc_service).translate_to;
                    if let Err(error) = self.begin_rewriting(&original.0, translate_to) {
                        tracing::warn!("Failed to start rewriting: {error:?}");
                        transition = CompositionState::None;
                        break;
                    }
                    candidates = rewrite::menu(&original.0, translate_to);
                    preview = original.0.clone();
                    suffix.clear();
                    raw_input.clear();
                    raw_hiragana.clear();
                    after_cursor.clear();
                    clauses.clear();
                    selection_index = 0;
                    corresponding_count = 0;
                    focus = 0;
                    unfocused = false;
                    overridden = true;
                    clause_list_open = false;
                    reconversion = Some(Reconversion::Whole(original.clone()));

                    self.switch_to_kana(&mode);
                    warn_on_error("locate the composition", self.update_pos());
                    warn_on_error(
                        "open the candidate list",
                        self.candidate_ui_open(&candidates.texts, 0),
                    );
                    self.show_rewrite(&mut ipc_service, &candidates, 0);
                    if candidates.texts.len() == 1 {
                        queue.push_front(ClientAction::RequestRewrite);
                    }
                }
                ClientAction::SelectRewrite(selection) => {
                    let next_index = match selection {
                        SetSelectionType::Up => {
                            step_selection(selection_index, -1, candidates.texts.len())
                        }
                        SetSelectionType::Down => {
                            step_selection(selection_index, 1, candidates.texts.len())
                        }
                        SetSelectionType::Number(number) => *number,
                    };
                    selection_index = next_index;
                    self.show_rewrite(&mut ipc_service, &candidates, selection_index);
                }
                ClientAction::RequestRewrite => {
                    if let Some(Reconversion::Whole(original)) = &reconversion {
                        let started =
                            self.start_rewrite(&ipc_service, &original.0, selection_index);
                        if started.is_err() {
                            let text_service = self.borrow()?;
                            let mut stored = text_service.borrow_mut_composition()?;
                            rewrite::apply(&mut stored, vec![rewrite::Update::Finished]);
                        }
                        warn_on_error("request the rewrite", started);
                        self.show_rewrite(&mut ipc_service, &candidates, selection_index);
                    }
                }
                ClientAction::AcceptRewrite => {
                    let text = {
                        let text_service = self.borrow()?;
                        let stored = text_service.borrow_composition()?;
                        stored.rewrite.text(selection_index).map(str::to_string)
                    };
                    if let (Some(text), Some(Reconversion::Whole(original))) = (text, &reconversion)
                    {
                        if let Err(error) = self.replace_selection(&original.0, &text) {
                            tracing::warn!("Failed to replace the selection: {error:?}");
                            self.abandon_input(Some(&mut ipc_service));
                            return Ok(());
                        }
                        preview = text;
                        suffix.clear();
                    }
                }
                ClientAction::TypeAfterSelection(text) => {
                    let collapsed = self.collapse_selection().unwrap_or_else(|error| {
                        tracing::warn!("Failed to collapse the selection: {error:?}");
                        false
                    });
                    if !collapsed {
                        return Ok(());
                    }
                    self.abandon_input(Some(&mut ipc_service));
                    preview.clear();
                    suffix.clear();
                    raw_input.clear();
                    raw_hiragana.clear();
                    after_cursor.clear();
                    clauses.clear();
                    candidates = Candidates::default();
                    selection_index = 0;
                    corresponding_count = 0;
                    focus = 0;
                    unfocused = false;
                    clause_list_open = false;
                    expanded = false;
                    reconversion = None;
                    self.update_context()?;
                    queue.push_front(ClientAction::AppendText(text.clone()));
                    queue.push_front(ClientAction::StartComposition);
                    continue;
                }
                ClientAction::Reconvert(original) => {
                    let begun = match self.begin_reconversion(&mut ipc_service, original) {
                        Err(error) if is_timeout(&error) => return Err(error),
                        begun => begun.unwrap_or_else(|error| {
                            tracing::warn!("Failed to reconvert: {error:?}");
                            None
                        }),
                    };
                    let Some((new_clauses, new_candidates)) = begun else {
                        warn_on_error(
                            "clear the text",
                            ipc_service.clear_text(String::new(), 0, false),
                        );
                        warn_on_error("end the composition", self.end_composition());
                        transition = CompositionState::None;
                        break;
                    };
                    clauses = new_clauses;
                    candidates = new_candidates;
                    preview = original.0.clone();
                    suffix.clear();
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor.clear();
                    selection_index = 0;
                    corresponding_count = 0;
                    focus = 0;
                    unfocused = false;
                    overridden = false;
                    manual = !super::settings::get(&mut ipc_service).live_conversion;
                    clause_list_open = false;
                    reconversion = Some(Reconversion::Whole(original.clone()));

                    self.switch_to_kana(&mode);
                    self.update_pos()?;
                    warn_on_error(
                        "open the candidate list",
                        self.candidate_ui_open(&candidates.texts, 0),
                    );
                    warn_on_error(
                        "show the candidates",
                        ipc_service
                            .set_candidates(&candidates, self.forget_target(&candidates))
                            .and_then(|()| ipc_service.set_selection(-1)),
                    );
                    self.candidate_ui_update(&candidates.texts, 0);
                }
                ClientAction::RestoreOriginal => {
                    let untouched = composition.state == CompositionState::Rewriting;
                    if let Some(Reconversion::Whole(original)) =
                        reconversion.as_ref().filter(|_| !untouched)
                    {
                        {
                            let text_service = self.borrow()?;
                            let mut stored = text_service.borrow_mut_composition()?;
                            stored.preview.clear();
                            stored.suffix.clear();
                        }
                        self.restore_text(&original.0)?;
                        preview = original.0.clone();
                    }
                    suffix.clear();
                    after_cursor.clear();
                    clauses.clear();
                    overridden = true;
                }
                ClientAction::EndComposition => {
                    let committed = committed_text(&preview, &suffix, overridden, &clauses);
                    let unknown = committed.is_empty() && !preview.is_empty();
                    clauses.clear();
                    let closed = self.candidate_ui_close();
                    self.end_composition()?;
                    warn_on_error("close the candidate list", closed);
                    let committed_index = selection_index;
                    selection_index = 0;
                    corresponding_count = 0;
                    candidates = Candidates::default();
                    preview.clear();
                    suffix.clear();
                    raw_input.clear();
                    raw_hiragana.clear();
                    after_cursor.clear();
                    clause_list_open = false;
                    reconversion = None;
                    warn_on_error("clear the candidates", ipc_service.clear_candidates());
                    warn_on_error(
                        "clear the text",
                        ipc_service.clear_text(committed, committed_index, unknown),
                    );
                }
                ClientAction::Resend(_) => {
                    let Some(pending) = composition.pending.as_ref() else {
                        return Ok(());
                    };
                    candidates = ipc_service.append_text(format!(
                        "{}{}",
                        with_shown_digits(&raw_input, &raw_hiragana),
                        pending.tail
                    ))?;
                    (selection_index, corresponding_count) = live_selection(&candidates);
                    manual = !super::settings::get(&mut ipc_service).live_conversion;
                    overridden = false;
                    clause_list_open = false;
                    (preview, suffix) =
                        self.show_input(&mut ipc_service, &candidates, manual, true)?;
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor = candidates.after_cursor.clone();
                    warn_on_error("locate the composition", self.update_pos());
                }
                ClientAction::AppendText(text) => {
                    clauses.clear();
                    let sent = typed(&mode, text);

                    let appended = ipc_service.append_text(sent.clone());
                    let response = if started {
                        appended.context(BeforeWrite)
                    } else {
                        appended
                    }?;
                    if !started && lost_by_append(&raw_input, &response.input, &sent) {
                        preview.push_str(&suffix);
                        suffix.clear();
                        overridden = true;
                        if !after_cursor.is_empty() {
                            warn_on_error(
                                "open the candidate list",
                                self.candidate_ui_open(&[], 0),
                            );
                        }
                        self.update_context()?;
                        queue.push_front(ClientAction::CommitAndType(text.clone()));
                        continue;
                    }
                    candidates = response;
                    (selection_index, corresponding_count) = live_selection(&candidates);
                    overridden = false;
                    clause_list_open = false;

                    let shown = self.show_input(
                        &mut ipc_service,
                        &candidates,
                        manual,
                        !after_cursor.is_empty(),
                    );
                    if started && shown.is_err() {
                        warn_on_error("close the candidate list", self.candidate_ui_close());
                        warn_on_error("clear the candidates", ipc_service.clear_candidates());
                        warn_on_error(
                            "clear the text",
                            ipc_service.clear_text(String::new(), 0, false),
                        );
                    }
                    (preview, suffix) = shown?;
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor = candidates.after_cursor.clone();
                    if std::mem::take(&mut started) {
                        warn_on_error("locate the composition", self.update_pos());
                    }
                }
                ClientAction::CancelText => {
                    {
                        let text_service = self.borrow()?;
                        let mut stored = text_service.borrow_mut_composition()?;
                        stored.preview.clear();
                        stored.suffix.clear();
                    }
                    self.set_text("", "")?;
                    preview.clear();
                    suffix.clear();
                    after_cursor.clear();
                }
                ClientAction::ShowReading => {
                    self.set_text(&raw_hiragana, "")?;
                    preview = raw_hiragana.clone();
                    suffix.clear();
                    selection_index = live_selection(&candidates).0;
                    overridden = false;
                    warn_on_error("clear the selection", ipc_service.set_selection(-1));
                    self.candidate_ui_update(&candidates.texts, selection_index);
                }
                ClientAction::InsertText(text) => {
                    reconversion = None;
                    self.start_composition()?;
                    self.set_text(text, "")?;
                    self.end_composition()?;
                }
                ClientAction::RemoveText => {
                    clauses.clear();
                    candidates = ipc_service.remove_text()?;
                    if lost_reading(&raw_hiragana, 2, &candidates.hiragana) {
                        self.end_lost_input(&mut ipc_service, &preview);
                        return Ok(());
                    }
                    (selection_index, corresponding_count) = live_selection(&candidates);
                    overridden = false;
                    clause_list_open = false;

                    (preview, suffix) = self.show_input(
                        &mut ipc_service,
                        &candidates,
                        manual,
                        !after_cursor.is_empty(),
                    )?;
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor = candidates.after_cursor.clone();
                }
                ClientAction::MoveCursor(offset) => {
                    clauses.clear();
                    if *offset > 0 && after_cursor.is_empty() {
                        warn_on_error("clear the selection", ipc_service.set_selection(-1));
                        continue;
                    }
                    candidates = ipc_service.move_cursor(*offset)?;
                    if lost_reading(&raw_hiragana, 1, &candidates.hiragana) {
                        self.end_lost_input(&mut ipc_service, &preview);
                        return Ok(());
                    }
                    (selection_index, corresponding_count) = live_selection(&candidates);
                    overridden = false;

                    (preview, suffix) = self.show_input(
                        &mut ipc_service,
                        &candidates,
                        manual,
                        !after_cursor.is_empty(),
                    )?;
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor = candidates.after_cursor.clone();
                }
                ClientAction::EditClauses(edit) => {
                    if *edit == ClauseEdit::Decide && decides_all(&clauses, focus) {
                        queue.clear();
                        queue.push_front(ClientAction::EndComposition);
                        transition = CompositionState::None;
                        continue;
                    }
                    let (request, value) = match edit {
                        ClauseEdit::Start => (ClauseAction::Start, i32::from(!manual)),
                        ClauseEdit::Focus(offset) => (ClauseAction::Focus, *offset),
                        ClauseEdit::Resize(offset) => (ClauseAction::Resize, *offset),
                        ClauseEdit::Next => (
                            ClauseAction::Select,
                            step_selection(selection_index, 1, candidates.texts.len()),
                        ),
                        ClauseEdit::Previous => (
                            ClauseAction::Select,
                            step_selection(selection_index, -1, candidates.texts.len()),
                        ),
                        ClauseEdit::Choose(index) => (ClauseAction::Select, *index),
                        ClauseEdit::Cancel => (ClauseAction::Cancel, 0),
                        ClauseEdit::SetText(_) => (ClauseAction::SetText, 0),
                        ClauseEdit::Decide => (ClauseAction::Decide, 0),
                        ClauseEdit::Revert => (ClauseAction::SetText, 0),
                        ClauseEdit::DeleteChar => (ClauseAction::DeleteChar, 0),
                        ClauseEdit::DeleteClause => (ClauseAction::DeleteClause, 0),
                        ClauseEdit::Insert(_) => (ClauseAction::Insert, 0),
                        ClauseEdit::Page(index) => (ClauseAction::Select, *index),
                    };
                    let text = match edit {
                        ClauseEdit::SetText(text) => text.clone(),
                        ClauseEdit::Insert(text) => typed(&mode, text),
                        ClauseEdit::Revert => clauses
                            .get(focus)
                            .map(|clause| clause.reading.clone())
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    let response = ipc_service.edit_clauses(request, value, text)?;
                    if matches!(edit, ClauseEdit::DeleteChar | ClauseEdit::DeleteClause)
                        && response.clauses.is_empty()
                        && response.composing_text.is_some()
                    {
                        clauses.clear();
                        queue.clear();
                        queue.push_front(ClientAction::EndComposition);
                        queue.push_front(ClientAction::CancelText);
                        transition = CompositionState::None;
                        continue;
                    }
                    let was_unfocused = unfocused;
                    unfocused = matches!(
                        edit,
                        ClauseEdit::Revert | ClauseEdit::DeleteChar | ClauseEdit::Insert(_)
                    );
                    let lost = response.clauses.is_empty()
                        && response
                            .composing_text
                            .as_ref()
                            .is_none_or(|text| text.hiragana.is_empty());
                    if lost && composition.state == CompositionState::Converting {
                        self.end_lost_input(&mut ipc_service, &preview);
                        return Ok(());
                    }
                    let reopen = !after_cursor.is_empty() || was_unfocused;
                    overridden = false;

                    if *edit == ClauseEdit::Cancel {
                        after_cursor.clear();
                        clauses.clear();
                        candidates = candidates_from(response.composing_text)?;
                        (selection_index, corresponding_count) = live_selection(&candidates);
                        clause_list_open = false;
                        (preview, suffix) =
                            self.show_input(&mut ipc_service, &candidates, manual, reopen)?;
                        raw_input = candidates.input.clone();
                        raw_hiragana = candidates.hiragana.clone();
                        continue;
                    }
                    if response.clauses.is_empty() {
                        transition = composition.state.clone();
                        continue;
                    }
                    after_cursor.clear();

                    let mut response = response;
                    let committed: String =
                        if matches!(edit, ClauseEdit::DeleteChar | ClauseEdit::DeleteClause) {
                            commit_decided_head(&mut response, || {
                                ipc_service.edit_clauses(
                                    ClauseAction::CommitFirst,
                                    0,
                                    String::new(),
                                )
                            })?
                        } else if *edit == ClauseEdit::Decide {
                            clauses
                                .iter()
                                .take(usize::try_from(response.committed).unwrap_or(0))
                                .map(|clause| clause.text.as_str())
                                .collect()
                        } else {
                            String::new()
                        };
                    clauses = response.clauses;
                    let (texts, decided) = clause_spans(&clauses);
                    focus = usize::try_from(response.focus).unwrap_or(0);
                    overridden = matches!(edit, ClauseEdit::SetText(_));
                    preview = texts.concat();
                    suffix.clear();
                    selection_index = response.selection;
                    corresponding_count = 0;
                    clause_list_open = matches!(
                        edit,
                        ClauseEdit::Next | ClauseEdit::Previous | ClauseEdit::Page(_)
                    ) || ((composition.clause_list_open
                        || (composition.state == CompositionState::Previewing
                            && !composition.text_overridden))
                        && edit.keeps_list_open());
                    candidates.set_clause_candidates(
                        response.candidates,
                        response.learned,
                        response.notes,
                        clauses
                            .get(focus)
                            .map_or("", |clause| clause.reading.as_str()),
                    );

                    if !committed.is_empty() {
                        self.mark_partially_committed(&mut reconversion)?;
                    }
                    self.set_clauses(&texts, &decided, focus, !unfocused, &committed)?;
                    if !committed.is_empty() {
                        self.update_pos()?;
                    }
                    if decided.iter().all(|&decided| decided) {
                        queue.clear();
                        queue.push_front(ClientAction::EndComposition);
                        transition = CompositionState::None;
                        continue;
                    }
                    if unfocused {
                        warn_on_error("close the candidate list", self.candidate_ui_close());
                    } else if reopen {
                        warn_on_error(
                            "open the candidate list",
                            self.candidate_ui_open(&candidates.texts, selection_index),
                        );
                    }
                    expanded = selecting && clause_list_open && expands_at(selection_index);
                    let selected = if clause_list_open {
                        selection_index
                    } else {
                        -1
                    };
                    warn_on_error(
                        "show the candidates",
                        ipc_service
                            .set_candidates(&candidates, self.forget_target(&candidates))
                            .and_then(|()| ipc_service.set_selection_view(selected, expanded)),
                    );
                    self.candidate_ui_update(&candidates.texts, selection_index);
                }
                ClientAction::SetIMEMode(mode) => {
                    self.end_composition()?;
                    let located = self
                        .focused_context()
                        .or_else(|_| self.borrow()?.context::<ITfContext>())
                        .and_then(|context| self.update_pos_at_selection(context));
                    if let Err(error) = located {
                        tracing::warn!("Failed to locate the selection: {error:?}");
                    }

                    {
                        let mut ime_state = IMEState::get()?;
                        ime_state.input_mode = mode.clone();
                        ime_state.initial_mode_applied = true;
                    }

                    warn_on_error("update the language bar", self.update_lang_bar());

                    let mode = match mode {
                        InputMode::Latin => "A",
                        InputMode::Kana => "あ",
                    };

                    warn_on_error("show the input mode", ipc_service.set_input_mode(mode));

                    selection_index = 0;
                    corresponding_count = 0;
                    preview.clear();
                    suffix.clear();
                    raw_input.clear();
                    raw_hiragana.clear();
                    after_cursor.clear();
                    clause_list_open = false;
                    warn_on_error(
                        "clear the text",
                        ipc_service.clear_text(String::new(), 0, false),
                    );
                    reconversion = None;
                    clauses.clear();
                }
                ClientAction::SetSelection(selection) => {
                    let texts = candidates.texts.clone();
                    let sub_texts = candidates.sub_texts.clone();

                    let next_index = match selection {
                        SetSelectionType::Down
                            if manual
                                && overridden
                                && selection_index == live_selection(&candidates).0 =>
                        {
                            0
                        }
                        SetSelectionType::Up => step_selection(selection_index, -1, texts.len()),
                        SetSelectionType::Down => step_selection(selection_index, 1, texts.len()),
                        SetSelectionType::Number(number) => *number,
                    };
                    let Some(text) = texts.get(next_index as usize).cloned() else {
                        transition = composition.state.clone();
                        continue;
                    };
                    selection_index = next_index;
                    expanded = selecting && expands_at(selection_index);

                    warn_on_error(
                        "show the selection",
                        ipc_service.set_selection_view(selection_index, expanded),
                    );
                    self.candidate_ui_update(&texts, selection_index);
                    overridden = false;
                    let sub_text = sub_texts
                        .get(selection_index as usize)
                        .cloned()
                        .unwrap_or_default();
                    let hiragana = candidates.hiragana.clone();
                    corresponding_count = candidates
                        .corresponding_count
                        .get(selection_index as usize)
                        .copied()
                        .unwrap_or(0);

                    preview = text.clone();
                    suffix = sub_text.clone();
                    raw_hiragana = hiragana.clone();

                    self.set_text(&text, &sub_text)?;
                }
                ClientAction::ShrinkText(text) | ClientAction::CommitAndType(text) => {
                    if matches!(action, ClientAction::CommitAndType(_)) {
                        let committed = committed_text(&preview, &suffix, overridden, &clauses);
                        let unknown = committed.is_empty();
                        ipc_service.clear_text(committed, selection_index, unknown)?;
                        manual = !super::settings::get(&mut ipc_service).live_conversion;
                        clause_list_open = false;
                        reconversion = None;
                    } else {
                        if suffix.is_empty() {
                            reconversion = None;
                        } else {
                            self.mark_partially_committed(&mut reconversion)?;
                        }
                        let committed = if overridden {
                            String::new()
                        } else {
                            preview.clone()
                        };
                        ipc_service.shrink_text(corresponding_count, committed, selection_index)?;
                    }
                    overridden = false;
                    clauses.clear();
                    let sent = typed(&mode, text);
                    candidates = ipc_service.append_text(sent.clone())?;
                    if matches!(action, ClientAction::ShrinkText(_))
                        && lost_by_append(&suffix, &candidates.input, &sent)
                    {
                        preview.push_str(&suffix);
                        suffix.clear();
                        if text.is_empty() {
                            self.end_lost_input(&mut ipc_service, &preview);
                            return Ok(());
                        }
                        overridden = true;
                        self.update_context()?;
                        queue.push_front(ClientAction::CommitAndType(text.clone()));
                        continue;
                    }
                    (selection_index, corresponding_count) = live_selection(&candidates);

                    let (text, sub_text) = shown_text(&candidates, manual);
                    {
                        let text_service = self.borrow()?;
                        let mut stored = text_service.borrow_mut_composition()?;
                        stored.reconversion = reconversion.clone();
                    }
                    self.shift_start(&preview, &text, &sub_text)?;

                    preview = text.clone();
                    suffix = sub_text.clone();
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor = candidates.after_cursor.clone();

                    self.refresh_candidates(&mut ipc_service, &candidates, selection_index);
                    self.update_pos()?;

                    transition = CompositionState::Composing;
                }
                ClientAction::CloseList => {
                    clause_list_open = false;
                    warn_on_error("clear the selection", ipc_service.set_selection(-1));
                }
                ClientAction::ForgetCandidate | ClientAction::ForgetRow(_) => {
                    let row = match &action {
                        ClientAction::ForgetRow(row) => *row,
                        _ => selection_index,
                    };
                    let Some((index, text)) = usize::try_from(row)
                        .ok()
                        .and_then(|index| Some((index, candidates.texts.get(index)?.clone())))
                    else {
                        continue;
                    };
                    if candidates.learned.get(index) != Some(&true)
                        && candidates.notes.get(index).is_some_and(|n| !n.is_empty())
                    {
                        continue;
                    }
                    let response = match ipc_service.forget_candidate(row, text.clone()) {
                        Ok(response) => response,
                        Err(error) if is_timeout(&error) => return Err(error),
                        Err(error) => {
                            tracing::warn!("Failed to forget the candidate: {error:?}");
                            shared::proto::ForgetCandidateResponse {
                                failed: true,
                                ..Default::default()
                            }
                        }
                    };
                    let removed = response.removed.max(0);
                    let shown = usize::try_from(removed).is_ok_and(|removed| {
                        candidates
                            .texts
                            .iter()
                            .skip(index)
                            .take(removed)
                            .any(|t| *t == preview)
                    });
                    for _ in 0..removed {
                        candidates.remove(index);
                    }
                    if response.learned.len() == candidates.texts.len() {
                        candidates.learned.clone_from(&response.learned);
                    } else if let Some(learned) =
                        candidates.learned.get_mut(index).filter(|_| removed == 0)
                    {
                        *learned &= response.failed;
                    }
                    let mut reselect = None;
                    if removed > 0 {
                        let chosen = (row..row + removed).contains(&selection_index);
                        selection_index = selection_after_removal(
                            selection_index,
                            row..row + removed,
                            candidates.texts.len(),
                        );
                        if chosen && !overridden {
                            match composition.state {
                                CompositionState::Converting => {
                                    queue.push_front(ClientAction::EditClauses(ClauseEdit::Page(
                                        selection_index,
                                    )));
                                    continue;
                                }
                                CompositionState::Previewing => {
                                    reselect = Some(ClientAction::SetSelection(
                                        SetSelectionType::Number(selection_index),
                                    ));
                                }
                                _ => {
                                    (selection_index, corresponding_count) =
                                        live_selection(&candidates);
                                    if shown {
                                        (preview, suffix) = self.show_input(
                                            &mut ipc_service,
                                            &candidates,
                                            manual,
                                            false,
                                        )?;
                                        continue;
                                    }
                                }
                            }
                        }
                    } else {
                        candidates
                            .notes
                            .resize(candidates.texts.len(), String::new());
                        if let Some(shown) = candidates.notes.get_mut(index) {
                            *shown = response.note().to_string();
                        }
                    }
                    let open = match composition.state {
                        CompositionState::Previewing => !overridden,
                        CompositionState::Converting => clause_list_open,
                        _ => false,
                    };
                    expanded = open && expanded && expands_at(selection_index);
                    let selected = if open { selection_index } else { -1 };
                    warn_on_error(
                        "show the candidates",
                        ipc_service
                            .set_candidates(&candidates, self.forget_target(&candidates))
                            .and_then(|()| ipc_service.set_selection_view(selected, expanded)),
                    );
                    self.candidate_ui_update(&candidates.texts, selection_index);
                    if let Some(action) = reselect {
                        queue.push_front(action);
                    }
                }
                ClientAction::CommitChar { last } => {
                    let Some(clause) = clauses.get(focus) else {
                        continue;
                    };
                    let mut characters = clause.text.graphemes(true);
                    let character = if *last {
                        characters.next_back()
                    } else {
                        characters.next()
                    };
                    let Some(character) = character else {
                        continue;
                    };
                    let response = ipc_service.edit_clauses(
                        ClauseAction::SetText,
                        0,
                        character.to_string(),
                    )?;
                    if response.clauses.is_empty() {
                        continue;
                    }
                    clauses = response.clauses;
                    let (texts, decided) = clause_spans(&clauses);
                    preview = texts.concat();
                    suffix.clear();
                    selection_index = response.selection;
                    clause_list_open = false;
                    candidates.set_clause_candidates(
                        response.candidates,
                        response.learned,
                        response.notes,
                        clauses
                            .get(focus)
                            .map_or("", |clause| clause.reading.as_str()),
                    );
                    if focus + 1 >= clauses.len() {
                        self.set_clauses(&texts, &decided, focus, true, "")?;
                        queue.clear();
                        queue.push_front(ClientAction::EndComposition);
                        transition = CompositionState::None;
                        continue;
                    }
                    let mut removed = 0;
                    let mut response = None;
                    for _ in 0..=focus {
                        let next = ipc_service.edit_clauses(
                            ClauseAction::CommitFirst,
                            0,
                            String::new(),
                        )?;
                        if next.clauses.len() + removed + 1 != texts.len() {
                            break;
                        }
                        removed += 1;
                        response = Some(next);
                    }
                    let Some(mut response) = response else {
                        self.set_clauses(&texts, &decided, focus, true, "")?;
                        self.refresh_candidates(&mut ipc_service, &candidates, selection_index);
                        continue;
                    };
                    let mut committed = texts
                        .iter()
                        .take(removed)
                        .map(String::as_str)
                        .collect::<String>();
                    committed.push_str(&commit_decided_head(&mut response, || {
                        ipc_service.edit_clauses(ClauseAction::CommitFirst, 0, String::new())
                    })?);
                    clauses = response.clauses;
                    let (texts, decided) = clause_spans(&clauses);
                    focus = usize::try_from(response.focus).unwrap_or(0);
                    preview = texts.concat();
                    suffix.clear();
                    selection_index = response.selection;
                    corresponding_count = 0;
                    clause_list_open = false;
                    unfocused = false;
                    candidates.set_clause_candidates(
                        response.candidates,
                        response.learned,
                        response.notes,
                        clauses
                            .get(focus)
                            .map_or("", |clause| clause.reading.as_str()),
                    );
                    self.mark_partially_committed(&mut reconversion)?;
                    self.set_clauses(&texts, &decided, focus, true, &committed)?;
                    self.update_pos()?;
                    if decided.iter().all(|&decided| decided) {
                        queue.clear();
                        queue.push_front(ClientAction::EndComposition);
                        transition = CompositionState::None;
                        continue;
                    }
                    self.refresh_candidates(&mut ipc_service, &candidates, 0);
                }
                ClientAction::CommitHead => {
                    let start = i32::from(!manual);
                    let started =
                        ipc_service.edit_clauses(ClauseAction::Start, start, String::new())?;
                    let reading_shown = preview == raw_hiragana;
                    let (text, reading) = match started.clauses.as_slice() {
                        [first, _, ..] => (first.text.clone(), first.reading.clone()),
                        _ => {
                            queue.push_front(ClientAction::EndComposition);
                            transition = CompositionState::None;
                            continue;
                        }
                    };
                    let first = if reading_shown {
                        ipc_service.edit_clauses(ClauseAction::SetText, 0, reading.clone())?;
                        reading
                    } else {
                        text
                    };
                    let committed =
                        ipc_service.edit_clauses(ClauseAction::CommitFirst, 0, String::new())?;
                    let first = if committed.clauses.len() < started.clauses.len() {
                        first
                    } else {
                        String::new()
                    };
                    let response =
                        ipc_service.edit_clauses(ClauseAction::Cancel, 0, String::new())?;

                    clauses.clear();
                    candidates = candidates_from(response.composing_text)?;
                    (selection_index, corresponding_count) = live_selection(&candidates);
                    clause_list_open = false;
                    overridden = false;
                    (preview, suffix) = shown_text(&candidates, manual);
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    let reopen = !after_cursor.is_empty() || unfocused;
                    after_cursor.clear();
                    unfocused = false;

                    if !first.is_empty() {
                        self.mark_partially_committed(&mut reconversion)?;
                    }
                    self.set_text_after(&first, &preview, &suffix)?;
                    self.update_pos()?;
                    if reopen {
                        warn_on_error(
                            "open the candidate list",
                            self.candidate_ui_open(&candidates.texts, selection_index),
                        );
                    }
                    self.refresh_candidates(&mut ipc_service, &candidates, selection_index);
                }
                ClientAction::SetTextWithType(_) | ClientAction::CycleKana => {
                    let keys = super::settings::get(&mut ipc_service).keys;
                    let progressive = Template::of(&keys) == Template::MsIme;
                    let clause = clauses
                        .get(focus)
                        .filter(|_| composition.state == CompositionState::Converting);
                    let (reading, input, current) = match clause {
                        Some(clause) => (&clause.reading, &clause.input, &clause.text),
                        None => (&raw_hiragana, &raw_input, &preview),
                    };
                    let shown = overridden.then_some(current.as_str());
                    let text = match &action {
                        ClientAction::SetTextWithType(kind) => {
                            form_text(*kind, reading, input, shown, progressive)
                        }
                        _ => {
                            let kind = match clause {
                                Some(clause) => next_kana(&clause.text, overridden, reading),
                                None => {
                                    next_kana(&format!("{preview}{suffix}"), overridden, reading)
                                }
                            };
                            form_text(kind, reading, input, None, false)
                        }
                    };

                    if clause.is_some() {
                        queue.push_front(ClientAction::EditClauses(ClauseEdit::SetText(text)));
                        continue;
                    }
                    self.set_text(&text, "")?;
                    preview = text;
                    suffix.clear();
                    overridden = true;
                    warn_on_error("clear the selection", ipc_service.set_selection(-1));
                }
            }
        }

        let has_tip = self
            .borrow()?
            .borrow_composition()?
            .tip_composition
            .is_some();
        if lost_composition(&transition, has_tip) {
            self.abandon_input(Some(&mut ipc_service));
            return Ok(());
        }

        let text_service = self.borrow()?;
        let mut composition = text_service.borrow_mut_composition()?;

        composition.preview = preview.clone();
        let left =
            transition == CompositionState::Rewriting && composition.rewrite_target.is_none();
        composition.state = if left {
            CompositionState::None
        } else {
            transition
        };
        composition.selection_index = selection_index;
        composition.manual_conversion = manual;
        composition.text_overridden = overridden;
        composition.after_cursor = after_cursor;
        composition.clause_list_open = clause_list_open;
        composition.expanded = expanded;
        composition.clauses = clauses;
        composition.unfocused = unfocused;
        composition.focus = focus;
        composition.reconversion = reconversion;
        composition.raw_input = raw_input.clone();
        composition.raw_hiragana = raw_hiragana.clone();
        composition.candidates = candidates;
        composition.suffix = suffix.clone();
        composition.corresponding_count = corresponding_count;
        composition.pending = None;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::ipc_service::TimedOut;
    use super::*;
    use ClientAction as A;
    use CompositionState as S;

    #[test]
    fn passes_the_key_only_for_a_lost_connection_before_any_write() {
        use super::super::ipc_service::test_support::lost_connection;

        for connector_fails in [false, true] {
            let lost = || lost_connection(connector_fails);
            assert!(passes_key_to_app(&lost().context(BeforeWrite), false));
            assert!(!passes_key_to_app(&lost().context(BeforeWrite), true));
            assert!(!passes_key_to_app(&lost(), false));
        }
        let app_error = anyhow::Error::from(tonic::Status::internal("server error"));
        assert!(!passes_key_to_app(&app_error.context(BeforeWrite), false));
    }

    #[test]
    fn keeps_the_selection_after_a_removal() {
        for (selection, removed, count, expected) in [
            (3, 1..2, 4, 2),
            (1, 3..4, 4, 1),
            (2, 2..3, 4, 2),
            (4, 4..5, 4, 3),
            (0, 0..1, 1, 0),
            (3, 0..2, 4, 1),
            (1, 0..2, 4, 0),
        ] {
            let moved = selection_after_removal(selection, removed.clone(), count);
            assert_eq!(moved, expected, "{selection} {removed:?}");
        }
    }

    #[test]
    fn accepts_only_a_forget_of_the_current_list() {
        use super::super::rewrite::accepted_forget;

        let mut composition = Composition {
            state: S::Previewing,
            candidates: Candidates {
                texts: vec!["一".into(), "二".into(), "三".into()],
                learned: vec![true, false, true],
                notes: Vec::new(),
                prediction_count: 1,
                ..Candidates::default()
            },
            ..Composition::default()
        };
        let id = composition.candidates.list_id();
        assert_eq!(accepted_forget(false, &composition, id, 0), Some(0));
        assert_eq!(accepted_forget(true, &composition, id, 0), None);
        for index in [-1, 1, 3] {
            assert_eq!(accepted_forget(false, &composition, id, index), None);
        }
        composition.candidates.remove(0);
        assert_eq!(composition.candidates.texts, ["二", "三"]);
        assert_eq!(composition.candidates.learned, [false, true]);
        assert_eq!(composition.candidates.prediction_count, 0);
        assert_eq!(accepted_forget(false, &composition, id, 1), None);
        let id = composition.candidates.list_id();
        assert_eq!(accepted_forget(false, &composition, id, 1), Some(1));
        composition.state = S::Rewriting;
        assert_eq!(accepted_forget(false, &composition, id, 1), None);
    }

    #[test]
    fn notices_a_composition_the_app_terminated_during_a_write() {
        for state in [S::Composing, S::Previewing, S::Converting] {
            assert!(lost_composition(&state, false), "{state:?}");
            assert!(!lost_composition(&state, true), "{state:?}");
        }
        assert!(!lost_composition(&S::None, false));
        assert!(!lost_composition(&S::Rewriting, false));
    }

    #[test]
    fn finishes_the_input_without_a_server() {
        assert_eq!(
            key_without_server(false, true),
            Some((vec![A::EndComposition], S::None))
        );
        assert_eq!(key_without_server(false, false), None);
        for in_input in [false, true] {
            assert_eq!(
                key_without_server(true, in_input),
                Some((vec![A::RestoreOriginal, A::EndComposition], S::None))
            );
        }

        let end = [A::EndComposition];
        assert_eq!(run_without_server(&end, &S::None, true), Offline::Ended);
        assert_eq!(
            run_without_server(&end_latin(), &S::None, true),
            Offline::Abandoned
        );
        assert_eq!(run_without_server(&end, &S::None, false), Offline::Fail);
        assert_eq!(
            run_without_server(&[A::RemoveText], &S::Composing, true),
            Offline::Fail
        );
    }

    #[test]
    fn passes_a_timed_out_key_that_is_not_in_the_document() {
        let typed = [A::AppendText("a".to_string())];
        let other = [A::RemoveText];
        for (marked, composing, types, ended, passes) in [
            (true, false, true, true, true),
            (true, false, true, false, true),
            (true, false, false, true, true),
            (true, false, false, false, true),
            (true, true, true, true, true),
            (true, true, true, false, false),
            (true, true, false, true, false),
            (true, true, false, false, false),
            (false, false, true, true, true),
            (false, false, true, false, false),
            (false, false, false, true, false),
            (false, false, false, false, false),
            (false, true, true, true, true),
            (false, true, true, false, false),
            (false, true, false, true, false),
            (false, true, false, false, false),
        ] {
            let mut error = anyhow::Error::from(TimedOut);
            if marked {
                error = error.context(BeforeWrite);
            }
            let actions = if types { &typed } else { &other };
            assert_eq!(
                passes_timed_out_key(&error, composing, actions, ended),
                passes,
                "{marked} {composing} {types} {ended}"
            );
        }
        assert!(A::CommitAndType("a".to_string()).types_text());
        assert!(A::ShrinkText("a".to_string()).types_text());
        assert!(A::TypeAfterSelection("a".to_string()).types_text());
        assert!(!A::TypeAfterSelection("a".to_string()).starts_input());
        assert!(A::CommitAndType("a".to_string()).starts_input());
        assert!(!A::TypeAfterSelection("a".to_string()).uses_context());
        assert!(A::EditClauses(ClauseEdit::Insert("a".to_string())).types_text());
        assert!(!A::ShrinkText(String::new()).types_text());
    }

    #[test]
    fn resends_the_digits_in_the_width_they_were_typed() {
        for (keys, shown, expected) in [
            ("12ji", "１２じ", "１２ji"),
            ("12ji", "1２じ", "1２ji"),
            ("12ji", "12じ", "12ji"),
            ("12ji", "１じ", "12ji"),
            ("aki", "あき", "aki"),
        ] {
            assert_eq!(with_shown_digits(keys, shown), expected, "{keys} {shown}");
        }
    }

    #[test]
    fn commits_the_decided_clauses_that_came_to_the_head() {
        let response = |clauses: &[(&str, bool)]| EditClausesResponse {
            clauses: clauses
                .iter()
                .map(|&(text, decided)| Clause {
                    text: text.to_string(),
                    decided,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let run = |start: &[(&str, bool)], replies: Vec<Result<EditClausesResponse>>| {
            let mut current = response(start);
            let mut replies = replies.into_iter();
            let committed = commit_decided_head(&mut current, || {
                replies
                    .next()
                    .unwrap_or_else(|| Err(anyhow::anyhow!("呼ばないはず")))
            });
            let rest: String = current.clauses.iter().map(|c| c.text.as_str()).collect();
            (committed.map_err(|error| is_timeout(&error)), rest)
        };
        let pair = |committed: &str, rest: &str| (Ok(committed.to_string()), rest.to_string());
        let start = [("あ", true), ("い", true), ("う", false)];

        assert_eq!(
            run(
                &start,
                vec![
                    Ok(response(&[("い", true), ("う", false)])),
                    Ok(response(&[("う", false)])),
                ]
            ),
            pair("あい", "う")
        );
        assert_eq!(
            run(
                &start,
                vec![
                    Ok(response(&[("い", true), ("う", false)])),
                    Err(anyhow::anyhow!("切断")),
                ]
            ),
            pair("あ", "いう")
        );
        assert_eq!(run(&start, vec![Ok(response(&start))]), pair("", "あいう"));
        assert_eq!(
            run(&start, vec![Err(TimedOut.into())]),
            (Err(true), "あいう".to_string())
        );
        assert_eq!(
            run(&[("あ", false), ("い", true)], vec![]),
            pair("", "あい")
        );
        assert_eq!(run(&[("あ", true)], vec![]), pair("", "あ"));
    }

    fn composition(state: CompositionState) -> Composition {
        Composition {
            state,
            raw_hiragana: "あい".to_string(),
            preview: "愛".to_string(),
            ..Composition::default()
        }
    }

    fn with_candidates(state: CompositionState) -> Composition {
        let mut composition = composition(state);
        composition.candidates.texts = vec!["愛".to_string(), "哀".to_string()];
        composition.candidates.sub_texts = vec![String::new(), String::new()];
        composition
    }

    #[test]
    fn detects_a_server_that_lost_the_input() {
        assert!(lost_by_append("kyou", "a", "a"));
        assert!(lost_by_append("kyou", "", "a"));
        assert!(lost_by_append("kyou", "1", "１"));
        assert!(!lost_by_append("", "k", "k"));
        assert!(!lost_by_append("k", "ka", "a"));
        assert!(!lost_by_append("kyou", "kyaou", "a"));
        assert!(lost_reading("きょう", 2, ""));
        assert!(!lost_reading("きょう", 2, "きょ"));
        assert!(!lost_reading("き", 2, ""));
        assert!(lost_reading("き", 1, ""));
        assert!(!lost_reading("", 1, ""));
    }

    #[test]
    fn predictions_come_before_the_shown_candidate() {
        let mut list = composition(S::Composing);
        list.candidates.texts = ["現在の設定", "原因", "下", "元"]
            .map(String::from)
            .to_vec();
        list.candidates.sub_texts = ["", "", "ん", ""].map(String::from).to_vec();
        list.candidates.corresponding_count = vec![2, 2, 1, 2];
        list.candidates.prediction_count = 2;

        assert_eq!(
            shown_text(&list.candidates, false),
            ("下".to_string(), "ん".to_string())
        );
        assert_eq!(live_selection(&list.candidates), (2, 1));
        assert_eq!(step_selection(2, -1, 4), 1);
        assert_eq!(
            ms(&list, UserAction::Tab),
            some(
                vec![A::SetSelection(SetSelectionType::Number(0))],
                S::Previewing
            )
        );
        list.suffix = "ん".to_string();
        assert_eq!(
            ms(&list, UserAction::Enter),
            some(vec![A::ShrinkText(String::new())], S::Composing)
        );
        assert_eq!(
            ms(&list, UserAction::Number(1)),
            some(vec![A::AppendText("1".to_string())], S::Composing)
        );
        list.state = S::Previewing;
        list.selection_index = 0;
        assert_eq!(
            ms(&list, UserAction::Number(2)),
            some(
                vec![
                    A::SetSelection(SetSelectionType::Number(1)),
                    A::EndComposition
                ],
                S::None
            )
        );
        list.candidates.prediction_count = 4;
        assert_eq!(live_selection(&list.candidates), (0, 2));
    }

    fn key(template: Template, shift: bool) -> KeyContext {
        KeyContext {
            template,
            shift,
            ctrl: false,
            wide_digit: false,
            selection: None,
        }
    }

    fn ms(composition: &Composition, action: UserAction) -> Option<(Vec<ClientAction>, S)> {
        decide(
            composition,
            &InputMode::Kana,
            action,
            &key(Template::MsIme, false),
        )
    }

    fn atok(composition: &Composition, action: UserAction) -> Option<(Vec<ClientAction>, S)> {
        decide(
            composition,
            &InputMode::Kana,
            action,
            &key(Template::Atok, false),
        )
    }

    fn some(actions: Vec<ClientAction>, state: S) -> Option<(Vec<ClientAction>, S)> {
        Some((actions, state))
    }

    fn end_latin() -> Vec<ClientAction> {
        vec![A::EndComposition, A::SetIMEMode(InputMode::Latin)]
    }

    #[test]
    fn reconversion_needs_a_selection() {
        let none = Composition::default();
        let text = SelectedText("今日".to_string());
        for template in [Template::MsIme, Template::Atok, Template::MacOs] {
            for mode in [InputMode::Kana, InputMode::Latin] {
                let without = key(template, false);
                assert_eq!(decide(&none, &mode, UserAction::Reconvert, &without), None);
                let with = KeyContext {
                    selection: Some(text.clone()),
                    ..key(template, false)
                };
                assert_eq!(
                    decide(&none, &mode, UserAction::Reconvert, &with),
                    some(vec![A::Reconvert(text.clone())], S::Converting)
                );
            }
        }
        assert!(!format!("{:?}", A::Reconvert(text)).contains("今日"));
    }

    #[test]
    fn rewriting_needs_a_selection() {
        let none = Composition::default();
        let text = SelectedText("今日".to_string());
        for mode in [InputMode::Kana, InputMode::Latin] {
            let without = key(Template::MsIme, false);
            assert_eq!(decide(&none, &mode, UserAction::Rewrite, &without), None);
            let with = KeyContext {
                selection: Some(text.clone()),
                ..key(Template::MsIme, false)
            };
            assert_eq!(
                decide(&none, &mode, UserAction::Rewrite, &with),
                some(vec![A::Rewrite(text.clone())], S::Rewriting)
            );
        }
        assert!(!format!("{:?}", A::Rewrite(text)).contains("今日"));
    }

    #[test]
    fn rewriting_keys() {
        use SetSelectionType::{Down, Number, Up};
        use UserAction as U;
        let mut list = with_candidates(S::Rewriting);
        list.text_overridden = true;
        let english = shared::proto::RewriteStyle::English;
        list.candidates = rewrite::menu("本文", english);
        list.rewrite = rewrite::Session::new(0, "本文", english);
        let select = |selection| some(vec![A::SelectRewrite(selection)], S::Rewriting);
        let request = some(vec![A::RequestRewrite], S::Rewriting);
        let typed = |text: &str| some(vec![A::TypeAfterSelection(text.to_string())], S::Composing);
        let cancel = some(vec![A::RestoreOriginal, A::EndComposition], S::None);
        for template in [Template::MsIme, Template::Atok, Template::MacOs] {
            for (action, expected) in [
                (U::Space, select(Down)),
                (U::Tab, select(Down)),
                (U::Navigation(Navigation::Down), select(Down)),
                (U::Navigation(Navigation::Up), select(Up)),
                (U::HeadOrPrevious, select(Up)),
                (
                    U::Number(2),
                    some(
                        vec![A::SelectRewrite(Number(1)), A::RequestRewrite],
                        S::Rewriting,
                    ),
                ),
                (U::Number(9), typed("9")),
                (U::Input('a'), typed("a")),
                (U::Enter, request.clone()),
                (U::CommitClause, request.clone()),
                (U::Escape, cancel.clone()),
                (U::Revert, cancel.clone()),
                (U::Backspace, cancel.clone()),
                (U::ToggleInputMode, some(end_latin(), S::None)),
                (U::Unknown, None),
            ] {
                let got = decide(&list, &InputMode::Kana, action, &key(template, false));
                assert_eq!(got, expected);
            }
            for action in [
                U::Delete,
                U::Home,
                U::End,
                U::Paging(true),
                U::Resize(1),
                U::CycleKana,
                U::Function(Function::Seven),
                U::Navigation(Navigation::Left),
                U::CtrlArrow(Navigation::Right),
            ] {
                let got = decide(&list, &InputMode::Kana, action, &key(template, false));
                assert_eq!(got, some(vec![], S::Rewriting));
            }
            let shift = key(template, true);
            assert_eq!(decide(&list, &InputMode::Kana, U::Tab, &shift), select(Up));
        }
        list.rewrite.request(0);
        rewrite::apply(
            &mut list,
            vec![rewrite::Update::Candidate(shared::proto::RewriteUpdate {
                text: "案".to_string(),
            })],
        );
        let swallowed = ms(&list, U::Enter);
        if list.rewrite.is_settling() {
            assert_eq!(swallowed, some(vec![], S::Rewriting));
        }
        std::thread::sleep(std::time::Duration::from_millis(350));
        let accept = some(vec![A::AcceptRewrite, A::EndComposition], S::None);
        assert_eq!(ms(&list, U::Enter), accept);
        list.selection_index = 1;
        assert_eq!(ms(&list, U::Enter), request);
        assert_eq!(committed_text("愛", "", true, &[]), "");
    }

    #[test]
    fn cancelling_a_reconversion_keeps_the_document() {
        let restore = some(vec![A::RestoreOriginal, A::EndComposition], S::None);
        let deleted = some(vec![A::CancelText, A::EndComposition], S::None);
        for reconversion in [
            Reconversion::Whole(SelectedText("愛".to_string())),
            Reconversion::Partial,
        ] {
            let again = |state| Composition {
                reconversion: Some(reconversion.clone()),
                raw_hiragana: "あ".to_string(),
                clauses: vec![Clause::default()],
                unfocused: true,
                ..composition(state)
            };
            let esc = UserAction::Escape;
            assert_eq!(ms(&again(S::Composing), esc), restore);
            assert_eq!(atok(&again(S::Previewing), UserAction::Escape), restore);
            assert_eq!(atok(&again(S::Converting), UserAction::Escape), restore);
            assert_eq!(ms(&again(S::Converting), UserAction::Escape), restore);
            assert_eq!(ms(&again(S::Converting), UserAction::Revert), restore);

            assert_eq!(ms(&again(S::Composing), UserAction::Backspace), deleted);
            assert_eq!(
                ms(&again(S::Composing), UserAction::Delete),
                Some((vec![], S::Composing))
            );
            assert_eq!(ms(&again(S::Previewing), UserAction::Backspace), deleted);
            let mac = key(Template::MacOs, false);
            let converting = again(S::Converting);
            assert_eq!(
                decide(
                    &converting,
                    &InputMode::Kana,
                    UserAction::Backspace,
                    &key(Template::MsIme, false)
                ),
                some(vec![A::EditClauses(ClauseEdit::DeleteChar)], S::Converting)
            );
            assert_eq!(
                decide(
                    &Composition {
                        unfocused: false,
                        ..converting
                    },
                    &InputMode::Kana,
                    UserAction::Backspace,
                    &mac
                ),
                deleted
            );
        }
    }

    #[test]
    fn none_state() {
        let c = Composition::default();
        assert_eq!(
            ms(&c, UserAction::Input('a')),
            some(
                vec![A::StartComposition, A::AppendText("a".to_string())],
                S::Composing
            )
        );
        assert_eq!(
            ms(&c, UserAction::Number(1)),
            some(
                vec![A::StartComposition, A::AppendText("1".to_string())],
                S::Composing
            )
        );
        let wide = KeyContext {
            template: Template::MsIme,
            shift: false,
            ctrl: false,
            wide_digit: true,
            selection: None,
        };
        assert_eq!(
            decide(&c, &InputMode::Kana, UserAction::Number(1), &wide),
            some(
                vec![A::StartComposition, A::AppendText("１".to_string())],
                S::Composing
            )
        );
        for action in [
            UserAction::Space,
            UserAction::Enter,
            UserAction::Escape,
            UserAction::Backspace,
            UserAction::Delete,
            UserAction::Navigation(Navigation::Left),
        ] {
            assert_eq!(ms(&c, action), None);
        }
        assert_eq!(
            ms(&c, UserAction::ToggleInputMode),
            some(vec![A::SetIMEMode(InputMode::Latin)], S::None)
        );
        assert_eq!(
            decide(
                &c,
                &InputMode::Latin,
                UserAction::ToggleInputMode,
                &key(Template::MsIme, false)
            ),
            some(vec![A::SetIMEMode(InputMode::Kana)], S::None)
        );
        assert_eq!(
            decide(
                &c,
                &InputMode::Latin,
                UserAction::Input('a'),
                &key(Template::MsIme, false)
            ),
            None
        );
    }

    #[test]
    fn composing_state() {
        let c = composition(S::Composing);
        assert_eq!(
            ms(&c, UserAction::Input('a')),
            some(vec![A::AppendText("a".to_string())], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Space),
            some(vec![A::EditClauses(ClauseEdit::Start)], S::Converting)
        );
        assert_eq!(
            ms(&c, UserAction::Enter),
            some(vec![A::EndComposition], S::None)
        );
        assert_eq!(
            ms(&c, UserAction::Escape),
            some(vec![A::CancelText, A::EndComposition], S::None)
        );
        assert_eq!(
            ms(&c, UserAction::Backspace),
            some(vec![A::RemoveText], S::Composing)
        );
        let mut one = composition(S::Composing);
        one.raw_hiragana = "あ".to_string();
        assert_eq!(
            ms(&one, UserAction::Backspace),
            some(vec![A::CancelText, A::EndComposition], S::None)
        );
        assert_eq!(ms(&c, UserAction::Delete), some(vec![], S::Composing));
        assert_eq!(
            ms(&c, UserAction::Navigation(Navigation::Left)),
            some(vec![A::MoveCursor(-1)], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Navigation(Navigation::Right)),
            some(vec![A::MoveCursor(1)], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Navigation(Navigation::Down)),
            some(
                vec![A::SetSelection(SetSelectionType::Number(0))],
                S::Previewing
            )
        );
        assert_eq!(
            ms(&c, UserAction::Tab),
            some(
                vec![A::SetSelection(SetSelectionType::Number(0))],
                S::Previewing
            )
        );
        assert_eq!(
            ms(&c, UserAction::Navigation(Navigation::Up)),
            some(vec![A::SetSelection(SetSelectionType::Up)], S::Previewing)
        );
        assert_eq!(
            atok(&c, UserAction::Navigation(Navigation::Down)),
            some(vec![A::CommitHead], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Function(Function::Eight)),
            some(
                vec![A::SetTextWithType(SetTextType::HalfKatakana)],
                S::Previewing
            )
        );
        assert_eq!(
            ms(&c, UserAction::CycleKana),
            some(vec![A::CycleKana], S::Previewing)
        );
        assert_eq!(
            ms(&c, UserAction::ToggleInputMode),
            some(end_latin(), S::None)
        );
        assert_eq!(
            ms(&c, UserAction::Number(3)),
            some(vec![A::AppendText("3".to_string())], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Paging(true)),
            some(vec![A::EndComposition], S::None)
        );
        assert_eq!(ms(&c, UserAction::Unknown), None);
        let mut inside = composition(S::Composing);
        inside.after_cursor = "い".to_string();
        assert_eq!(
            ms(&inside, UserAction::Space),
            some(vec![A::EditClauses(ClauseEdit::Start)], S::Converting)
        );
        assert_eq!(
            ms(&inside, UserAction::Delete),
            some(vec![A::MoveCursor(1), A::RemoveText], S::Composing)
        );
        assert_eq!(
            ms(&inside, UserAction::Tab),
            some(
                vec![
                    A::MoveCursor(TO_END),
                    A::SetSelection(SetSelectionType::Number(0))
                ],
                S::Previewing
            )
        );
    }

    #[test]
    fn previewing_state() {
        let c = with_candidates(S::Previewing);
        assert_eq!(
            ms(&c, UserAction::Input('a')),
            some(vec![A::ShrinkText("a".to_string())], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Enter),
            some(vec![A::EndComposition], S::None)
        );
        let mut rest = with_candidates(S::Previewing);
        rest.suffix = "い".to_string();
        assert_eq!(
            ms(&rest, UserAction::Enter),
            some(vec![A::ShrinkText(String::new())], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Space),
            some(vec![A::SetSelection(SetSelectionType::Down)], S::Previewing)
        );
        for (template, edit) in [
            (Template::MsIme, ClauseEdit::Resize(-1)),
            (Template::Atok, ClauseEdit::Focus(-1)),
        ] {
            assert_eq!(
                decide(
                    &c,
                    &InputMode::Kana,
                    UserAction::Navigation(Navigation::Left),
                    &key(template, true)
                ),
                some(
                    vec![A::EditClauses(ClauseEdit::Start), A::EditClauses(edit)],
                    S::Converting
                )
            );
        }
        assert_eq!(
            ms(&c, UserAction::Escape),
            some(vec![A::ShowReading], S::Composing)
        );
        assert_eq!(
            atok(&c, UserAction::Escape),
            some(vec![A::CancelText, A::EndComposition], S::None)
        );
        assert_eq!(
            ms(&c, UserAction::Backspace),
            some(vec![A::RemoveText], S::Composing)
        );
        assert_eq!(
            atok(&c, UserAction::Backspace),
            some(vec![A::ShowReading], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Delete),
            some(vec![A::ForgetCandidate], S::Previewing)
        );
        for (action, index) in [(UserAction::Home, 0), (UserAction::End, 1)] {
            assert_eq!(
                ms(&c, action),
                some(
                    vec![A::SetSelection(SetSelectionType::Number(index))],
                    S::Previewing
                )
            );
        }
        for action in [UserAction::Home, UserAction::End] {
            assert_eq!(atok(&c, action), some(vec![], S::Previewing));
        }
        let ctrl = |template, action| {
            let key = KeyContext {
                ctrl: true,
                ..key(template, false)
            };
            decide(&c, &InputMode::Kana, action, &key)
        };
        let resegment = |edit| {
            some(
                vec![A::EditClauses(ClauseEdit::Start), A::EditClauses(edit)],
                S::Converting,
            )
        };
        let right = || UserAction::Navigation(Navigation::Right);
        assert_eq!(
            ctrl(Template::MsIme, right()),
            resegment(ClauseEdit::Focus(1))
        );
        assert_eq!(
            ctrl(Template::Atok, right()),
            resegment(ClauseEdit::Resize(1))
        );
        assert_eq!(
            ctrl(Template::MsIme, UserAction::Resize(-1)),
            resegment(ClauseEdit::Resize(-1))
        );
        assert_eq!(
            ctrl(Template::MsIme, UserAction::CtrlArrow(Navigation::Right)),
            resegment(ClauseEdit::Focus(1))
        );
        assert_eq!(
            ms(
                &composition(S::Converting),
                UserAction::CtrlArrow(Navigation::Left)
            ),
            some(vec![A::EditClauses(ClauseEdit::Focus(-1))], S::Converting)
        );
        assert_eq!(
            ms(
                &composition(S::Composing),
                UserAction::CtrlArrow(Navigation::Left)
            ),
            some(vec![A::MoveCursor(i32::MIN)], S::Composing)
        );
        let select = |index| {
            some(
                vec![A::SetSelection(SetSelectionType::Number(index))],
                S::Previewing,
            )
        };
        assert_eq!(ctrl(Template::MsIme, UserAction::Home), select(0));
        assert_eq!(ctrl(Template::MsIme, UserAction::End), select(1));
        assert_eq!(
            ctrl(Template::Atok, UserAction::Home),
            resegment(ClauseEdit::Focus(i32::MIN))
        );
        assert_eq!(
            ctrl(Template::MsIme, UserAction::HeadOrPrevious),
            some(vec![A::SetSelection(SetSelectionType::Up)], S::Previewing)
        );
        assert_eq!(
            decide(
                &c,
                &InputMode::Kana,
                UserAction::Tab,
                &key(Template::MsIme, true)
            ),
            some(vec![A::SetSelection(SetSelectionType::Up)], S::Previewing)
        );
        assert_eq!(
            ms(&c, UserAction::Number(2)),
            some(
                vec![
                    A::SetSelection(SetSelectionType::Number(1)),
                    A::EndComposition
                ],
                S::None
            )
        );
        assert_eq!(
            ms(&c, UserAction::Number(5)),
            some(vec![A::ShrinkText("5".to_string())], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Function(Function::Six)),
            some(
                vec![A::SetTextWithType(SetTextType::Hiragana)],
                S::Previewing
            )
        );
        assert_eq!(
            ms(&c, UserAction::ToggleInputMode),
            some(end_latin(), S::None)
        );
        let mut overridden = with_candidates(S::Previewing);
        overridden.text_overridden = true;
        assert_eq!(
            ms(&overridden, UserAction::Input('a')),
            some(vec![A::CommitAndType("a".to_string())], S::Composing)
        );
        assert_eq!(
            ms(&overridden, UserAction::Navigation(Navigation::Right)),
            some(vec![], S::Previewing)
        );
        assert_eq!(
            ms(&overridden, UserAction::Navigation(Navigation::Left)),
            some(vec![A::MoveCursor(-1)], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Paging(true)),
            some(
                vec![A::SetSelection(SetSelectionType::Number(0))],
                S::Previewing
            )
        );
    }

    #[test]
    fn left_and_right_move_clauses_until_the_list_expands() {
        let press = |composition: &Composition, direction, key: &KeyContext| {
            decide(
                composition,
                &InputMode::Kana,
                UserAction::Navigation(direction),
                key,
            )
        };
        let ms_key = key(Template::MsIme, false);
        let atok_key = key(Template::Atok, false);

        let mut list = with_candidates(S::Previewing);
        list.candidates.texts = (0..12).map(|n| n.to_string()).collect();
        let resegment = |edit| {
            some(
                vec![A::EditClauses(ClauseEdit::Start), A::EditClauses(edit)],
                S::Converting,
            )
        };
        assert_eq!(
            press(&list, Navigation::Right, &ms_key),
            resegment(ClauseEdit::Focus(1))
        );
        assert_eq!(
            press(&list, Navigation::Left, &atok_key),
            resegment(ClauseEdit::Resize(-1))
        );
        list.expanded = true;
        list.selection_index = 9;
        assert_eq!(
            press(&list, Navigation::Left, &ms_key),
            some(
                vec![A::SetSelection(SetSelectionType::Number(4))],
                S::Previewing
            )
        );
        assert_eq!(
            press(&list, Navigation::Right, &ms_key),
            some(
                vec![A::SetSelection(SetSelectionType::Number(11))],
                S::Previewing
            )
        );

        let mut clauses = with_candidates(S::Converting);
        clauses.candidates.texts = (0..12).map(|n| n.to_string()).collect();
        clauses.clauses = vec![Clause::default()];
        let focus = some(vec![A::EditClauses(ClauseEdit::Focus(1))], S::Converting);
        assert_eq!(press(&clauses, Navigation::Right, &ms_key), focus);
        assert_eq!(
            press(&clauses, Navigation::Right, &atok_key),
            some(vec![A::EditClauses(ClauseEdit::Resize(1))], S::Converting)
        );
        clauses.clause_list_open = true;
        assert_eq!(press(&clauses, Navigation::Right, &ms_key), focus);
        assert_eq!(
            press(&clauses, Navigation::Right, &key(Template::MsIme, true)),
            some(vec![A::EditClauses(ClauseEdit::Resize(1))], S::Converting)
        );
        let ctrl_key = KeyContext {
            ctrl: true,
            ..key(Template::MsIme, false)
        };
        assert_eq!(press(&clauses, Navigation::Right, &ctrl_key), focus);
        let home: fn() -> UserAction = || UserAction::Home;
        for (action, index, clause) in [(home, 0, i32::MIN), (|| UserAction::End, 11, i32::MAX)] {
            assert_eq!(
                decide(&clauses, &InputMode::Kana, action(), &ms_key),
                some(vec![A::EditClauses(ClauseEdit::Page(index))], S::Converting)
            );
            assert_eq!(
                decide(&clauses, &InputMode::Kana, action(), &atok_key),
                some(
                    vec![A::EditClauses(ClauseEdit::Focus(clause))],
                    S::Converting
                )
            );
        }
        let end = |composition: &Composition| {
            decide(composition, &InputMode::Kana, UserAction::End, &ctrl_key)
        };
        assert_eq!(
            end(&clauses),
            some(vec![A::EditClauses(ClauseEdit::Page(11))], S::Converting)
        );
        assert_eq!(
            decide(
                &clauses,
                &InputMode::Kana,
                UserAction::Tab,
                &key(Template::MsIme, true)
            ),
            some(vec![A::EditClauses(ClauseEdit::Previous)], S::Converting)
        );
        clauses.expanded = true;
        clauses.selection_index = 5;
        assert_eq!(
            press(&clauses, Navigation::Right, &ms_key),
            some(vec![A::EditClauses(ClauseEdit::Page(10))], S::Converting)
        );
        clauses.selection_index = 10;
        assert_eq!(
            press(&clauses, Navigation::Right, &ms_key),
            some(vec![A::EditClauses(ClauseEdit::Page(0))], S::Converting)
        );
        assert_eq!(press(&clauses, Navigation::Right, &ctrl_key), focus);
        clauses.clause_list_open = false;
        clauses.expanded = false;
        assert_eq!(press(&clauses, Navigation::Right, &ms_key), focus);
        assert_eq!(
            end(&clauses),
            some(
                vec![A::EditClauses(ClauseEdit::Focus(i32::MAX))],
                S::Converting
            )
        );
    }

    #[test]
    fn commit_clause_decides_the_focused_clause() {
        let clause = |decided| Clause {
            decided,
            ..Clause::default()
        };
        let converting = |decided: &[bool], focus| {
            let mut c = with_candidates(S::Converting);
            c.clauses = decided.iter().map(|&decided| clause(decided)).collect();
            c.focus = focus;
            c
        };
        let decide_it = some(vec![A::EditClauses(ClauseEdit::Decide)], S::Converting);
        let end = some(vec![A::EndComposition], S::None);
        for (composition, expected) in [
            (converting(&[false, false, false], 1), &decide_it),
            (converting(&[true, false, false], 1), &decide_it),
            (converting(&[true, false, true], 1), &end),
            (converting(&[false], 0), &end),
        ] {
            assert_eq!(&ms(&composition, UserAction::CommitClause), expected);
            assert_eq!(&atok(&composition, UserAction::CommitClause), expected);
            assert_eq!(
                &atok(&composition, UserAction::Navigation(Navigation::Down)),
                expected
            );
        }
    }

    #[test]
    fn mozc_cancels_converts_and_commits_like_its_keymap() {
        let press = |composition: &Composition, action, shift| {
            decide(
                composition,
                &InputMode::Kana,
                action,
                &key(Template::Mozc, shift),
            )
        };
        let composing = composition(S::Composing);
        let start = some(vec![A::EditClauses(ClauseEdit::Start)], S::Converting);
        assert_eq!(press(&composing, UserAction::SpaceOrPrevious, true), start);
        for action in [UserAction::EndOrNext, UserAction::EndOrCommitFirst] {
            assert_eq!(
                press(&composing, action, false),
                some(vec![A::MoveCursor(TO_END)], S::Composing)
            );
        }
        assert_eq!(
            press(&composing, UserAction::Paging(true), false),
            some(vec![], S::Composing)
        );

        let mut converting = with_candidates(S::Converting);
        converting.clauses = vec![Clause::default(), Clause::default()];
        converting.focus = 1;
        let reading = some(
            vec![A::EditClauses(ClauseEdit::Cancel), A::ShowReading],
            S::Composing,
        );
        for action in [
            UserAction::Escape,
            UserAction::Backspace,
            UserAction::Delete,
        ] {
            assert_eq!(press(&converting, action, false), reading);
        }
        assert_eq!(
            press(&converting, UserAction::SpaceOrPrevious, true),
            some(vec![A::EditClauses(ClauseEdit::Previous)], S::Converting)
        );
        assert_eq!(
            press(&converting, UserAction::EndOrCommitFirst, false),
            some(
                vec![
                    A::EditClauses(ClauseEdit::Focus(i32::MIN)),
                    A::EditClauses(ClauseEdit::Decide),
                ],
                S::Converting
            )
        );
        assert_eq!(
            press(&converting, UserAction::End, false),
            some(
                vec![A::EditClauses(ClauseEdit::Focus(i32::MAX))],
                S::Converting
            )
        );
        converting.unfocused = true;
        assert_eq!(
            press(&converting, UserAction::Input('a'), false),
            some(vec![A::CommitAndType("a".to_string())], S::Composing)
        );
        converting.unfocused = false;
        converting.clause_list_open = true;
        assert_eq!(
            press(&converting, UserAction::ForgetCandidate, false),
            some(vec![A::ForgetCandidate], S::Converting)
        );
        assert_eq!(
            press(&converting, UserAction::Navigation(Navigation::Down), true),
            press(&converting, UserAction::Paging(true), false)
        );
        converting.clauses.truncate(1);
        assert_eq!(
            press(&converting, UserAction::EndOrCommitFirst, false),
            some(vec![A::EndComposition], S::None)
        );

        let previewing = with_candidates(S::Previewing);
        for action in [
            UserAction::Escape,
            UserAction::Backspace,
            UserAction::Delete,
        ] {
            assert_eq!(
                press(&previewing, action, false),
                some(vec![A::ShowReading], S::Composing)
            );
        }
    }

    #[test]
    fn space_first_selects_the_shown_candidate() {
        assert_eq!(
            ms(&composition(S::Composing), UserAction::HeadOrPrevious),
            some(vec![A::MoveCursor(i32::MIN)], S::Composing)
        );
        assert_eq!(
            ms(&composition(S::Converting), UserAction::HeadOrPrevious),
            some(vec![A::EditClauses(ClauseEdit::Previous)], S::Converting)
        );
        let mut c = with_candidates(S::Converting);
        c.selection_index = 1;
        let open = some(vec![A::EditClauses(ClauseEdit::Page(1))], S::Converting);
        assert_eq!(ms(&c, UserAction::Space), open);
        assert_eq!(ms(&c, UserAction::Tab), open);
        assert_eq!(ms(&c, UserAction::Navigation(Navigation::Down)), open);
        assert_eq!(
            atok(&c, UserAction::Navigation(Navigation::Down)),
            some(vec![A::EndComposition], S::None)
        );
        let next = some(vec![A::EditClauses(ClauseEdit::Next)], S::Converting);
        c.clause_list_open = true;
        assert_eq!(ms(&c, UserAction::Space), next);
        c.clause_list_open = false;
        c.text_overridden = true;
        assert_eq!(ms(&c, UserAction::Space), next);
    }

    #[test]
    fn converting_state() {
        let c = composition(S::Converting);
        assert_eq!(
            ms(&c, UserAction::Space),
            some(vec![A::EditClauses(ClauseEdit::Page(0))], S::Converting)
        );
        assert_eq!(
            ms(&c, UserAction::Enter),
            some(vec![A::EndComposition], S::None)
        );
        assert_eq!(
            ms(&c, UserAction::Navigation(Navigation::Left)),
            some(vec![A::EditClauses(ClauseEdit::Focus(-1))], S::Converting)
        );
        assert_eq!(
            decide(
                &c,
                &InputMode::Kana,
                UserAction::Navigation(Navigation::Left),
                &key(Template::MsIme, true)
            ),
            some(vec![A::EditClauses(ClauseEdit::Resize(-1))], S::Converting)
        );
        assert_eq!(
            ms(&c, UserAction::Navigation(Navigation::Right)),
            some(vec![A::EditClauses(ClauseEdit::Focus(1))], S::Converting)
        );
        assert_eq!(
            atok(&c, UserAction::Navigation(Navigation::Right)),
            some(vec![A::EditClauses(ClauseEdit::Resize(1))], S::Converting)
        );
        assert_eq!(
            ms(&c, UserAction::Navigation(Navigation::Up)),
            some(vec![A::EditClauses(ClauseEdit::Previous)], S::Converting)
        );
        assert_eq!(
            ms(&c, UserAction::Escape),
            some(vec![A::EditClauses(ClauseEdit::Revert)], S::Converting)
        );
        assert_eq!(
            atok(&c, UserAction::Escape),
            some(vec![A::CancelText, A::EndComposition], S::None)
        );
        assert_eq!(
            atok(&c, UserAction::Backspace),
            some(
                vec![A::EditClauses(ClauseEdit::Cancel), A::ShowReading],
                S::Composing
            )
        );
        assert_eq!(
            ms(&c, UserAction::Input('a')),
            some(vec![A::CommitAndType("a".to_string())], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Number(1)),
            some(vec![A::CommitAndType("1".to_string())], S::Composing)
        );
        assert_eq!(
            ms(&c, UserAction::Function(Function::Ten)),
            some(
                vec![A::SetTextWithType(SetTextType::HalfLatin)],
                S::Converting
            )
        );
        assert_eq!(
            ms(&c, UserAction::CycleKana),
            some(vec![A::CycleKana], S::Converting)
        );
        assert_eq!(
            ms(&c, UserAction::ToggleInputMode),
            some(end_latin(), S::None)
        );
        assert_eq!(
            ms(&c, UserAction::Delete),
            some(
                vec![
                    A::EditClauses(ClauseEdit::Page(c.selection_index)),
                    A::ForgetCandidate
                ],
                S::Converting
            )
        );
        for change in [(|c| c.unfocused = true) as fn(&mut Composition), |c| {
            c.text_overridden = true
        }] {
            let mut closed = composition(S::Converting);
            change(&mut closed);
            assert_eq!(ms(&closed, UserAction::Delete), some(vec![], S::Converting));
        }
        let mut open = composition(S::Converting);
        open.clause_list_open = true;
        open.candidates.texts = vec!["愛".to_string(), "哀".to_string()];
        assert_eq!(
            ms(&open, UserAction::Number(2)),
            some(vec![A::EditClauses(ClauseEdit::Choose(1))], S::Converting)
        );
        assert_eq!(
            ms(&open, UserAction::Escape),
            some(vec![A::CloseList], S::Converting)
        );
    }
}
