use std::cmp::{max, min};

use crate::{
    engine::user_action::UserAction,
    extension::VKeyExt as _,
    tsf::factory::{TextServiceFactory, TextServiceFactory_Impl},
};

use super::{
    candidate_page::index_for_number,
    client_action::{ClauseEdit, ClientAction, SetSelectionType, SetTextType},
    full_width::to_fullwidth,
    input_mode::InputMode,
    ipc_service::{candidates_from, Candidates, IPCService},
    keymap::{self, Mapped, Modifiers, Template},
    state::IMEState,
    text_util::{form_text, to_half_katakana, to_katakana},
    user_action::{Function, Navigation},
};
use windows::Win32::{
    Foundation::WPARAM,
    UI::{
        Input::KeyboardAndMouse::{VK_CONTROL, VK_MENU, VK_SHIFT},
        TextServices::{ITfComposition, ITfCompositionSink_Impl, ITfContext},
    },
};

use anyhow::{Context, Result};
use shared::proto::{edit_clauses_request::Action as ClauseAction, Clause};
use std::collections::VecDeque;
use unicode_segmentation::UnicodeSegmentation;

/// カーソルを読みの末尾へ戻す移動量
const TO_END: i32 = i32::MAX;

#[derive(Default, Clone, PartialEq, Debug)]
pub enum CompositionState {
    #[default]
    None,
    Composing,
    Previewing,
    /// 文節変換中
    Converting,
}

#[derive(Default, Clone, Debug)]
pub struct Composition {
    pub preview: String, // text to be previewed
    pub suffix: String,  // text to be appended after preview
    pub raw_input: String,
    pub raw_hiragana: String,

    pub corresponding_count: i32, // corresponding count of the preview

    pub selection_index: i32,
    pub candidates: Candidates,

    /// ライブ変換を使わない（かなのまま入力し、Space で変換する）。入力を始めたときに設定から決める
    pub manual_conversion: bool,
    /// F6〜F10 で、候補とは別の文字列を表示している（学習しない）
    pub text_overridden: bool,
    /// カーソルより後の読み。空ならカーソルは末尾
    pub after_cursor: String,
    /// 文節変換中に、注目文節の候補を選び始めたか（番号で選べる）
    pub clause_list_open: bool,
    /// 文節変換中で、注目文節を強調していない（Microsoft IME の Esc・Backspace の後）
    pub unfocused: bool,
    /// 文節変換中の文節と、注目している位置
    pub clauses: Vec<Clause>,
    pub focus: usize,
    /// 入力中の文字のうち、カーソルより前の文字数（UTF-16）
    pub caret: i32,
    /// 入力を始めた位置より後の文章。入力中は変わらないので、始めるときに読んだものを使う
    pub following: String,

    pub state: CompositionState,
    pub tip_composition: Option<ITfComposition>,
}

/// 候補一覧を開いているときに、現在ページの番号の候補を選んで確定する。
///
/// 一覧を開いていないか、番号に候補が無ければ `None`（数字は入力になる）。
fn number_key(
    composition: &Composition,
    number: i8,
) -> Option<(Vec<ClientAction>, CompositionState)> {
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

    // 確定は Enter と同じ。残りの読みがあれば、続けて変換する
    let select = ClientAction::SetSelection(SetSelectionType::Number(index as i32));
    Some(
        if candidates
            .sub_texts
            .get(index)
            .is_none_or(|sub_text| sub_text.is_empty())
        {
            (
                vec![select, ClientAction::EndComposition],
                CompositionState::None,
            )
        } else {
            (
                vec![select, ClientAction::ShrinkText("".to_string())],
                CompositionState::Composing,
            )
        },
    )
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

/// 無変換キーで次に表示するかな。`shown` は F6〜F10 などで表示している文字列。
fn next_kana(shown: Option<&str>, reading: &str) -> SetTextType {
    match shown {
        Some(shown) if shown == to_katakana(reading) => SetTextType::HalfKatakana,
        Some(shown) if shown == to_half_katakana(reading) => SetTextType::Hiragana,
        _ => SetTextType::Katakana,
    }
}

/// 変換中の文節で、無変換キーを押して次に表示するかな。漢字などはまずひらがなにする。
fn next_clause_kana(clause: &Clause) -> SetTextType {
    if clause.text == clause.reading {
        SetTextType::Katakana
    } else if clause.text == to_katakana(&clause.reading) {
        SetTextType::HalfKatakana
    } else {
        SetTextType::Hiragana
    }
}

/// 変換し直した直後に表示する、確定前の文字列と残り。
/// ライブ変換を使わないときは、かなのまま表示する（候補は候補ウィンドウに出す）
fn shown_text(candidates: &Candidates, manual: bool) -> (String, String) {
    if manual {
        (candidates.hiragana.clone(), String::new())
    } else {
        (
            candidates.texts.first().cloned().unwrap_or_default(),
            candidates.sub_texts.first().cloned().unwrap_or_default(),
        )
    }
}

impl ITfCompositionSink_Impl for TextServiceFactory_Impl {
    #[macros::anyhow]
    fn OnCompositionTerminated(
        &self,
        _ecwrite: u32,
        _pcomposition: windows::core::Ref<ITfComposition>,
    ) -> Result<()> {
        // if user clicked outside the composition, the composition will be terminated
        tracing::debug!("OnCompositionTerminated");

        let actions = vec![ClientAction::EndComposition];
        self.handle_action(&actions, CompositionState::None)?;

        Ok(())
    }
}

impl TextServiceFactory {
    #[tracing::instrument]
    pub fn process_key(
        &self,
        context: Option<&ITfContext>,
        wparam: WPARAM,
    ) -> Result<Option<(Vec<ClientAction>, CompositionState)>> {
        if context.is_none() {
            return Ok(None);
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
        // 矢印などの動きもキーテンプレートで変わるので、入力中はいつも設定を見る
        let configurable = keymap::is_configurable(wparam.0, modifiers, composing);
        let mut template = Template::MsIme;
        let mut mapped = None;
        if composing || configurable {
            let mut ipc_service = IMEState::get()?
                .ipc_service
                .clone()
                .context("ipc_service is None")?;
            let keys = super::settings::get(&mut ipc_service).keys;
            template = Template::of(&keys);
            if configurable {
                let kana = mode == InputMode::Kana;
                mapped = keymap::map(&keys, wparam.0, modifiers, composing, kana);
            }
        }
        let atok = template == Template::Atok;
        let ms = template == Template::MsIme;

        let action = match mapped {
            Some(Mapped::Action(action)) => action,
            Some(Mapped::ImeOn) => {
                let actions = vec![ClientAction::SetIMEMode(InputMode::Kana)];
                return Ok(Some((actions, CompositionState::None)));
            }
            Some(Mapped::ImeOff) => {
                let mut actions = vec![ClientAction::SetIMEMode(InputMode::Latin)];
                if composing {
                    actions.insert(0, ClientAction::EndComposition);
                }
                return Ok(Some((actions, CompositionState::None)));
            }
            Some(Mapped::WideSpace) => {
                let actions = vec![ClientAction::InsertText("\u{3000}".to_string())];
                return Ok(Some((actions, CompositionState::None)));
            }
            // check shortcut keys
            None if modifiers.ctrl => return Ok(None),
            None => UserAction::try_from(wparam.0)?,
        };

        // カーソルが読みの途中にあるか
        let inside = !composition.after_cursor.is_empty();
        // 読みが 1 文字なら、消すと入力が終わる（表示の文字数は変換で変わるので使わない）
        let last_one = composition.raw_hiragana.chars().count() == 1;
        let discard = || {
            (
                CompositionState::None,
                vec![ClientAction::CancelText, ClientAction::EndComposition],
            )
        };
        // 途中の読みは変換できないので、末尾へ戻してから操作する
        let at_end = |action: ClientAction| {
            if inside {
                vec![ClientAction::MoveCursor(TO_END), action]
            } else {
                vec![action]
            }
        };
        let first_or_next = |selection: SetSelectionType| {
            let selection = if inside || composition.manual_conversion {
                // ライブ変換を使わないときと、読みを表示しているときは、先頭の候補から
                SetSelectionType::Number(0)
            } else {
                selection
            };
            (
                CompositionState::Previewing,
                at_end(ClientAction::SetSelection(selection)),
            )
        };

        // 文字を打ったら、今の表示を確定して、次の入力を始める
        let commit_and_type = |text: String| {
            (
                CompositionState::Composing,
                vec![ClientAction::CommitAndType(text)],
            )
        };

        // Enter は表示している分を確定して、残りがあれば続けて入力する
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

        // PageUp・PageDown をアプリに渡すと、入力中の文字列が壊れる
        if let (true, UserAction::Paging(down)) = (composing, &action) {
            let down = *down;
            let selection = usize::try_from(composition.selection_index).unwrap_or(0);
            let count = composition.candidates.texts.len();
            // 候補の一覧では、次（前）のページの先頭へ移る
            let page = |selection: usize| {
                let size = shared::CANDIDATE_PAGE_SIZE as usize;
                let start = selection / size * size;
                let next = if down {
                    start.saturating_add(size)
                } else {
                    start.saturating_sub(size)
                };
                (if next < count { next } else { start }) as i32
            };
            // 入力中は、Microsoft IME と同じように表示している分を確定する
            return Ok(Some(match composition.state {
                CompositionState::Composing => {
                    (vec![ClientAction::EndComposition], CompositionState::None)
                }
                // ATOK の変換中は、注目文節の 1 字だけを確定する
                CompositionState::Converting if atok => (
                    vec![ClientAction::CommitChar { last: !down }],
                    CompositionState::Converting,
                ),
                CompositionState::Converting if composition.clause_list_open => (
                    vec![ClientAction::EditClauses(ClauseEdit::Page(page(selection)))],
                    CompositionState::Converting,
                ),
                CompositionState::Previewing
                    if !atok && !composition.text_overridden && count > 0 =>
                {
                    (
                        vec![ClientAction::SetSelection(SetSelectionType::Number(page(
                            selection,
                        )))],
                        CompositionState::Previewing,
                    )
                }
                _ => (vec![], composition.state.clone()),
            }));
        }

        let (transition, actions) = match composition.state {
            CompositionState::None => match action {
                UserAction::Input(char) if mode == InputMode::Kana => (
                    CompositionState::Composing,
                    vec![
                        ClientAction::StartComposition,
                        ClientAction::AppendText(char.to_string()),
                    ],
                ),
                UserAction::Number(number) if mode == InputMode::Kana => (
                    CompositionState::Composing,
                    vec![
                        ClientAction::StartComposition,
                        ClientAction::AppendText(number.to_string()),
                    ],
                ),
                UserAction::ToggleInputMode => (
                    CompositionState::None,
                    vec![match mode {
                        InputMode::Kana => ClientAction::SetIMEMode(InputMode::Latin),
                        InputMode::Latin => ClientAction::SetIMEMode(InputMode::Kana),
                    }],
                ),
                _ => {
                    return Ok(None);
                }
            },
            CompositionState::Composing => match action {
                UserAction::Input(char) => (
                    CompositionState::Composing,
                    vec![ClientAction::AppendText(char.to_string())],
                ),
                UserAction::Number(number) => (
                    CompositionState::Composing,
                    vec![ClientAction::AppendText(number.to_string())],
                ),
                UserAction::Backspace if last_one && !inside => discard(),
                UserAction::Backspace => {
                    (CompositionState::Composing, vec![ClientAction::RemoveText])
                }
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
                UserAction::Escape => discard(),
                UserAction::CommitClause if atok => commit_head(),
                UserAction::CommitClause => enter(),
                UserAction::Navigation(Navigation::Down) if atok => commit_head(),
                UserAction::Resize(step) => (
                    CompositionState::Composing,
                    vec![ClientAction::MoveCursor(step)],
                ),
                UserAction::Revert => (CompositionState::Composing, vec![]),
                UserAction::Navigation(direction) => match direction {
                    Navigation::Right => (
                        CompositionState::Composing,
                        vec![ClientAction::MoveCursor(1)],
                    ),
                    Navigation::Left => (
                        CompositionState::Composing,
                        vec![ClientAction::MoveCursor(-1)],
                    ),
                    Navigation::Up => first_or_next(SetSelectionType::Up),
                    Navigation::Down => first_or_next(SetSelectionType::Down),
                },
                UserAction::ToggleInputMode => (
                    CompositionState::None,
                    vec![
                        ClientAction::EndComposition,
                        ClientAction::SetIMEMode(InputMode::Latin),
                    ],
                ),
                UserAction::Tab => first_or_next(SetSelectionType::Down),
                // 最初の Space は文節に分けるだけで、表示は変えない。次の候補は 2 回目から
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
                    return Ok(None);
                }
            },
            CompositionState::Previewing => match action {
                // F6〜F10 の表示は読み全体を差し替えていて、選んでいた候補とは長さが違う。
                // 途中までの確定にすると文字が欠けるので、表示している全体を確定する
                UserAction::Input(char) if composition.text_overridden => {
                    commit_and_type(char.to_string())
                }
                UserAction::Number(number) if composition.text_overridden => {
                    commit_and_type(number.to_string())
                }
                UserAction::Input(char) => (
                    CompositionState::Composing,
                    vec![ClientAction::ShrinkText(char.to_string())],
                ),
                UserAction::Number(number) => match number_key(&composition, number) {
                    Some((actions, transition)) => (transition, actions),
                    None => (
                        CompositionState::Composing,
                        vec![ClientAction::ShrinkText(number.to_string())],
                    ),
                },
                // ATOK の後退は、変換を取り消して読みに戻す
                UserAction::Backspace if atok => show_reading(),
                UserAction::Backspace if last_one => discard(),
                UserAction::Backspace => {
                    (CompositionState::Composing, vec![ClientAction::RemoveText])
                }
                UserAction::Delete | UserAction::End => (CompositionState::Previewing, vec![]),
                UserAction::Resize(step) if step > 0 && composition.text_overridden => {
                    (CompositionState::Previewing, vec![])
                }
                UserAction::Resize(step) => (
                    CompositionState::Composing,
                    vec![ClientAction::MoveCursor(step)],
                ),
                UserAction::Home => (
                    CompositionState::Composing,
                    vec![ClientAction::MoveCursor(i32::MIN)],
                ),
                UserAction::Enter | UserAction::CommitClause => enter(),
                // 変換中の Esc は、ATOK では全部消し、ほかは読みに戻る
                UserAction::Escape if atok => discard(),
                UserAction::Escape | UserAction::Revert => show_reading(),
                UserAction::Navigation(direction) => match direction {
                    // F6〜F10 の表示は末尾にカーソルがある。入力中に戻すと、続けて打った
                    // ときに全体が確定されず、表示が置き換わる
                    Navigation::Right if composition.text_overridden => {
                        (CompositionState::Previewing, vec![])
                    }
                    Navigation::Right => (
                        CompositionState::Composing,
                        vec![ClientAction::MoveCursor(1)],
                    ),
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
                UserAction::ToggleInputMode => (
                    CompositionState::None,
                    vec![
                        ClientAction::EndComposition,
                        ClientAction::SetIMEMode(InputMode::Latin),
                    ],
                ),
                UserAction::Space | UserAction::Tab => (
                    CompositionState::Previewing,
                    vec![ClientAction::SetSelection(SetSelectionType::Down)],
                ),
                UserAction::Function(key) => (
                    CompositionState::Previewing,
                    vec![ClientAction::SetTextWithType(set_text_type(key))],
                ),
                UserAction::CycleKana => {
                    (CompositionState::Previewing, vec![ClientAction::CycleKana])
                }
                _ => {
                    return Ok(None);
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
                    if composition.clauses.len() <= 1 {
                        (CompositionState::None, vec![ClientAction::EndComposition])
                    } else {
                        edit(ClauseEdit::CommitFirst)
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
                    // Microsoft IME の Esc・Backspace は、一覧を閉じ、次に注目文節だけを戻す
                    UserAction::Escape | UserAction::Revert | UserAction::Backspace
                        if ms && composition.clause_list_open =>
                    {
                        (CompositionState::Converting, vec![ClientAction::CloseList])
                    }
                    UserAction::Escape | UserAction::Revert if ms && !composition.unfocused => {
                        edit(ClauseEdit::Revert)
                    }
                    // 文節が 1 つなら、2 回目で消える。複数なら、全体が読みに戻る
                    UserAction::Escape | UserAction::Revert
                        if ms && composition.clauses.len() <= 1 =>
                    {
                        discard()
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
                    // 注目を外した文節には、続けて打った字を足す
                    UserAction::Input(char) if composition.unfocused => {
                        edit(ClauseEdit::Insert(char.to_string()))
                    }
                    UserAction::Number(number) if composition.unfocused => {
                        edit(ClauseEdit::Insert(number.to_string()))
                    }
                    // 注目を外した後の変換は、最初の候補から
                    UserAction::Space
                    | UserAction::Tab
                    | UserAction::Navigation(Navigation::Down)
                        if composition.unfocused =>
                    {
                        edit(ClauseEdit::Choose(0))
                    }
                    // 左右キーは、ATOK では文節の伸び縮みで、Shift を足すと文節の移動。ほかは逆
                    UserAction::Navigation(direction @ (Navigation::Left | Navigation::Right)) => {
                        let step = if direction == Navigation::Left { -1 } else { 1 };
                        if modifiers.shift != atok {
                            edit(ClauseEdit::Resize(step))
                        } else {
                            edit(ClauseEdit::Focus(step))
                        }
                    }
                    UserAction::Resize(step) => edit(ClauseEdit::Resize(step)),
                    UserAction::Home => edit(ClauseEdit::Focus(i32::MIN)),
                    UserAction::End => edit(ClauseEdit::Focus(i32::MAX)),
                    UserAction::CommitClause => commit_clause(),
                    // ATOK の下キーは、候補を選んでいなければ先頭の文節の確定
                    UserAction::Navigation(Navigation::Down)
                        if atok && !composition.clause_list_open =>
                    {
                        commit_clause()
                    }
                    UserAction::Space
                    | UserAction::Tab
                    | UserAction::Navigation(Navigation::Down) => edit(ClauseEdit::Next),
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
                            None => commit_and_type(number.to_string()),
                        }
                    }
                    UserAction::Input(char) => commit_and_type(char.to_string()),
                    UserAction::Enter => {
                        (CompositionState::None, vec![ClientAction::EndComposition])
                    }
                    UserAction::Escape if atok => discard(),
                    UserAction::Escape | UserAction::Revert => revert(),
                    UserAction::Backspace if atok => revert(),
                    UserAction::Backspace if last_one => discard(),
                    UserAction::Backspace => {
                        (CompositionState::Composing, vec![ClientAction::RemoveText])
                    }
                    // F6〜F10 と無変換は、注目文節だけを変える
                    UserAction::Function(key) => (
                        CompositionState::Converting,
                        vec![ClientAction::SetTextWithType(set_text_type(key))],
                    ),
                    UserAction::CycleKana => {
                        (CompositionState::Converting, vec![ClientAction::CycleKana])
                    }
                    UserAction::ToggleInputMode => (
                        CompositionState::None,
                        vec![
                            ClientAction::EndComposition,
                            ClientAction::SetIMEMode(InputMode::Latin),
                        ],
                    ),
                    UserAction::Delete if atok && modifiers.shift => edit(ClauseEdit::DeleteClause),
                    // アプリに渡すと、入力中の文字列が壊れる
                    UserAction::Delete => (CompositionState::Converting, vec![]),
                    _ => {
                        return Ok(None);
                    }
                }
            }
        };

        Ok(Some((actions, transition)))
    }

    #[tracing::instrument]
    pub fn handle_key(&self, context: Option<&ITfContext>, wparam: WPARAM) -> Result<bool> {
        if let Some(context) = context {
            self.borrow_mut()?.context = Some(context.clone());
        } else {
            return Ok(false);
        };

        if let Some((actions, transition)) = self.process_key(context, wparam)? {
            self.handle_action(&actions, transition)?;
        } else {
            return Ok(false);
        }

        Ok(true)
    }

    /// 候補が変わった後の候補ウィンドウの更新
    fn refresh_candidates(
        &self,
        ipc_service: &mut IPCService,
        texts: &[String],
        selection_index: i32,
    ) -> Result<()> {
        ipc_service.set_candidates(texts.to_vec())?;
        // 一覧を開いていない間は、ui に選択と番号を出させない
        ipc_service.set_selection(-1)?;
        self.candidate_ui_update(texts, selection_index);
        Ok(())
    }

    /// 入力中の表示。戻り値は (確定前の文字列, 残り)。
    ///
    /// カーソルが読みの途中なら、読みを表示してそこに置き、候補は出さない。
    /// `reopen` は、閉じた候補ウィンドウを開き直す（途中から末尾へ戻ったとき）。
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
            self.candidate_ui_close()?;
            ipc_service.set_selection(-1)?;
            return Ok((candidates.hiragana.clone(), String::new()));
        }

        let (text, sub_text) = shown_text(candidates, manual);
        self.set_text(&text, &sub_text)?;
        if reopen {
            self.candidate_ui_open(&candidates.texts, 0)?;
        }
        self.refresh_candidates(ipc_service, &candidates.texts, 0)?;
        Ok((text, sub_text))
    }

    #[tracing::instrument]
    pub fn handle_action(
        &self,
        actions: &[ClientAction],
        transition: CompositionState,
    ) -> Result<()> {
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
        let mut corresponding_count = composition.corresponding_count.clone();
        let mut candidates = composition.candidates.clone();
        let mut selection_index = composition.selection_index;
        let mut manual = composition.manual_conversion;
        let mut overridden = composition.text_overridden;
        let mut after_cursor = composition.after_cursor.clone();
        let mut clause_list_open = composition.clause_list_open;
        let mut clauses = composition.clauses.clone();
        let mut unfocused = composition.unfocused;
        let mut focus = composition.focus;
        let mut ipc_service = IMEState::get()?
            .ipc_service
            .clone()
            .context("ipc_service is None")?;
        let mut transition = transition;

        // 左文脈は server が使うときだけ、文書から読んで送る
        if !super::settings::get(&mut ipc_service).skip_context {
            self.update_context()?;
        }

        // 処理の途中で次の操作を足すことがあるので、順に取り出す
        let mut queue: VecDeque<ClientAction> = actions.iter().cloned().collect();
        while let Some(action) = queue.pop_front() {
            match &action {
                ClientAction::StartComposition => {
                    self.start_composition()?;
                    self.update_pos()?;
                    manual = !super::settings::get(&mut ipc_service).live_conversion;
                    overridden = false;
                    self.candidate_ui_open(&[], 0)?;
                }
                ClientAction::EndComposition => {
                    // 入力全体を確定するときだけ、確定した候補を server に伝える（学習に使う）
                    let committed = if suffix.is_empty() && (!overridden || !clauses.is_empty()) {
                        preview.clone()
                    } else {
                        String::new()
                    };
                    clauses.clear();
                    // 文書への確定に失敗しても、候補一覧は必ず閉じる
                    let closed = self.candidate_ui_close();
                    self.end_composition()?;
                    closed?;
                    let committed_index = selection_index;
                    selection_index = 0;
                    corresponding_count = 0;
                    preview.clear();
                    suffix.clear();
                    raw_input.clear();
                    raw_hiragana.clear();
                    after_cursor.clear();
                    clause_list_open = false;
                    ipc_service.set_candidates(vec![])?;
                    ipc_service.clear_text(committed, committed_index)?;
                }
                ClientAction::AppendText(text) => {
                    clauses.clear();
                    let text = match mode {
                        InputMode::Kana => to_fullwidth(text, false),
                        InputMode::Latin => text.to_string(),
                    };

                    candidates = ipc_service.append_text(text)?;
                    selection_index = 0;
                    corresponding_count =
                        candidates.corresponding_count.first().copied().unwrap_or(0);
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
                ClientAction::CancelText => {
                    // 入力中の文字を文書へ書き込まずに捨てる（EndComposition が確定する前に空にする）
                    self.set_text("", "")?;
                    preview.clear();
                    suffix.clear();
                    after_cursor.clear();
                }
                ClientAction::ShowReading => {
                    self.set_text(&raw_hiragana, "")?;
                    preview = raw_hiragana.clone();
                    suffix.clear();
                    selection_index = 0;
                    overridden = false;
                    ipc_service.set_selection(-1)?;
                    self.candidate_ui_update(&candidates.texts, selection_index);
                }
                ClientAction::InsertText(text) => {
                    self.start_composition()?;
                    self.set_text(text, "")?;
                    self.end_composition()?;
                }
                ClientAction::RemoveText => {
                    clauses.clear();
                    candidates = ipc_service.remove_text()?;
                    // 候補が変わるので、選択は先頭に戻す
                    selection_index = 0;
                    corresponding_count =
                        candidates.corresponding_count.first().copied().unwrap_or(0);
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
                    // 末尾から右へは動かない。変換中なら、選択の表示だけ消す
                    if *offset > 0 && after_cursor.is_empty() {
                        ipc_service.set_selection(-1)?;
                        continue;
                    }
                    candidates = ipc_service.move_cursor(*offset)?;
                    selection_index = 0;
                    corresponding_count =
                        candidates.corresponding_count.first().copied().unwrap_or(0);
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
                    // 先頭の文節だけを確定する。文節が 1 つなら、全体の確定になる
                    let mut committed_first = None;
                    if *edit == ClauseEdit::CommitFirst {
                        if clauses.len() <= 1 {
                            queue.clear();
                            queue.push_front(ClientAction::EndComposition);
                            transition = CompositionState::None;
                            continue;
                        }
                        committed_first = clauses.first().map(|clause| clause.text.clone());
                    }
                    let (request, value) = match edit {
                        // 1 は、ライブ変換で表示している変換結果を保って区切る
                        ClauseEdit::Start => (ClauseAction::Start, i32::from(!manual)),
                        ClauseEdit::Focus(offset) => (ClauseAction::Focus, *offset),
                        ClauseEdit::Resize(offset) => (ClauseAction::Resize, *offset),
                        ClauseEdit::Next => {
                            (ClauseAction::Select, selection_index.saturating_add(1))
                        }
                        ClauseEdit::Previous => (ClauseAction::Select, max(0, selection_index - 1)),
                        ClauseEdit::Choose(index) => (ClauseAction::Select, *index),
                        ClauseEdit::Cancel => (ClauseAction::Cancel, 0),
                        ClauseEdit::SetText(_) => (ClauseAction::SetText, 0),
                        ClauseEdit::CommitFirst => (ClauseAction::CommitFirst, 0),
                        ClauseEdit::Revert => (ClauseAction::SetText, 0),
                        ClauseEdit::DeleteChar => (ClauseAction::DeleteChar, 0),
                        ClauseEdit::DeleteClause => (ClauseAction::DeleteClause, 0),
                        ClauseEdit::Insert(_) => (ClauseAction::Insert, 0),
                        ClauseEdit::Page(index) => (ClauseAction::Select, *index),
                    };
                    let text = match edit {
                        ClauseEdit::SetText(text) => text.clone(),
                        // 通常の入力と同じく、記号は全角にする
                        ClauseEdit::Insert(text) => match mode {
                            InputMode::Kana => to_fullwidth(text, false),
                            InputMode::Latin => text.clone(),
                        },
                        ClauseEdit::Revert => clauses
                            .get(focus)
                            .map(|clause| clause.reading.clone())
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    let response = ipc_service.edit_clauses(request, value, text)?;
                    // 消して文節が無くなったら、入力を捨てる
                    // （`composing_text` の無い空の応答は、server が状態を失った場合）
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
                    // Microsoft IME と同じように、注目を外している間は候補ウィンドウを出さない
                    let was_unfocused = unfocused;
                    unfocused = matches!(
                        edit,
                        ClauseEdit::Revert | ClauseEdit::DeleteChar | ClauseEdit::Insert(_)
                    );
                    // server が再起動するなどして状態を失うと、応答が空になる。
                    // Converting のままだとキーが効かないので、表示中の文字列を確定して終える
                    let lost = response.clauses.is_empty()
                        && response
                            .composing_text
                            .as_ref()
                            .is_none_or(|text| text.hiragana.is_empty());
                    if lost && composition.state == CompositionState::Converting {
                        let closed = self.candidate_ui_close();
                        self.end_composition()?;
                        closed?;
                        selection_index = 0;
                        corresponding_count = 0;
                        preview.clear();
                        suffix.clear();
                        raw_input.clear();
                        raw_hiragana.clear();
                        after_cursor.clear();
                        clause_list_open = false;
                        clauses.clear();
                        transition = CompositionState::None;
                        ipc_service.set_candidates(vec![])?;
                        break;
                    }
                    // server はカーソルを末尾へ戻してから分ける
                    let reopen = !after_cursor.is_empty() || was_unfocused;
                    after_cursor.clear();
                    overridden = false;

                    if *edit == ClauseEdit::Cancel {
                        clauses.clear();
                        candidates = candidates_from(response.composing_text)?;
                        selection_index = 0;
                        clause_list_open = false;
                        corresponding_count =
                            candidates.corresponding_count.first().copied().unwrap_or(0);
                        (preview, suffix) =
                            self.show_input(&mut ipc_service, &candidates, manual, false)?;
                        raw_input = candidates.input.clone();
                        raw_hiragana = candidates.hiragana.clone();
                        continue;
                    }
                    if response.clauses.is_empty() {
                        transition = composition.state.clone();
                        continue;
                    }

                    // 確定できなかったとき（server が文節を減らさなかった）は、位置をずらさない
                    let committed_first =
                        committed_first.filter(|_| response.clauses.len() < clauses.len());
                    clauses = response.clauses;
                    let texts: Vec<String> =
                        clauses.iter().map(|clause| clause.text.clone()).collect();
                    focus = usize::try_from(response.focus).unwrap_or(0);
                    // 文節を置き換えた後に同じキーを押すと、次の形にする
                    overridden = matches!(edit, ClauseEdit::SetText(_));
                    preview = texts.concat();
                    suffix.clear();
                    selection_index = response.selection;
                    corresponding_count = 0;
                    // 候補を選ぶ操作の後は、番号でも選べる
                    clause_list_open = matches!(
                        edit,
                        ClauseEdit::Next | ClauseEdit::Previous | ClauseEdit::Page(_)
                    );
                    candidates.sub_texts = vec![String::new(); response.candidates.len()];
                    candidates.corresponding_count = vec![0; response.candidates.len()];
                    candidates.texts = response.candidates;

                    let committed = committed_first.as_deref().unwrap_or_default();
                    self.set_clauses(&texts, focus, !unfocused, committed)?;
                    if !committed.is_empty() {
                        self.update_pos()?;
                    }
                    // カーソルが途中だった間も、候補ウィンドウを閉じている
                    if unfocused {
                        self.candidate_ui_close()?;
                    } else if reopen {
                        self.candidate_ui_open(&candidates.texts, selection_index)?;
                    }
                    ipc_service.set_candidates(candidates.texts.clone())?;
                    ipc_service.set_selection(if clause_list_open {
                        selection_index
                    } else {
                        -1
                    })?;
                    self.candidate_ui_update(&candidates.texts, selection_index);
                }
                ClientAction::SetIMEMode(mode) => {
                    self.start_composition()?;
                    self.update_pos()?;
                    self.end_composition()?;

                    let mut ime_state = IMEState::get()?;
                    ime_state.input_mode = mode.clone();
                    // 利用者が切り替えた後は、最初の入力モードを当てない
                    ime_state.initial_mode_applied = true;

                    // update the language bar
                    self.update_lang_bar()?;

                    let mode = match mode {
                        InputMode::Latin => "A",
                        InputMode::Kana => "あ",
                    };

                    ipc_service.set_input_mode(mode)?;

                    selection_index = 0;
                    corresponding_count = 0;
                    preview.clear();
                    suffix.clear();
                    raw_input.clear();
                    raw_hiragana.clear();
                    after_cursor.clear();
                    clause_list_open = false;
                    ipc_service.clear_text(String::new(), 0)?;
                    clauses.clear();
                }
                ClientAction::SetSelection(selection) => {
                    let texts = candidates.texts.clone();
                    let sub_texts = candidates.sub_texts.clone();

                    let next_index = match selection {
                        // F6〜F10 で表示を差し替えただけで、候補をまだ出していないときは、先頭から
                        SetSelectionType::Down if manual && overridden && selection_index == 0 => 0,
                        SetSelectionType::Up => max(0, selection_index - 1),
                        SetSelectionType::Down => min(texts.len() as i32 - 1, selection_index + 1),
                        SetSelectionType::Number(number) => *number,
                    };
                    // 候補が無い番号は、何もしない
                    let Some(text) = texts.get(next_index as usize).cloned() else {
                        transition = composition.state.clone();
                        continue;
                    };
                    selection_index = next_index;

                    ipc_service.set_selection(selection_index as i32)?;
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
                // どちらも、入力中の文字列を終了せずに開始位置をずらして確定する。同じキーの中で
                // 終了と開始を続けると、確定した文字列が次の入力で置き換わるアプリがある（RichEdit）
                ClientAction::ShrinkText(text) | ClientAction::CommitAndType(text) => {
                    if matches!(action, ClientAction::CommitAndType(_)) {
                        let committed = if suffix.is_empty() && (!overridden || !clauses.is_empty())
                        {
                            preview.clone()
                        } else {
                            String::new()
                        };
                        ipc_service.clear_text(committed, selection_index)?;
                        manual = !super::settings::get(&mut ipc_service).live_conversion;
                        clause_list_open = false;
                    } else {
                        let committed = if overridden {
                            String::new()
                        } else {
                            preview.clone()
                        };
                        ipc_service.shrink_text(
                            corresponding_count.clone(),
                            committed,
                            selection_index,
                        )?;
                    }
                    overridden = false;
                    clauses.clear();
                    let text = match mode {
                        InputMode::Kana => to_fullwidth(text, false),
                        InputMode::Latin => text.to_string(),
                    };
                    candidates = ipc_service.append_text(text)?;
                    selection_index = 0;

                    let (text, sub_text) = shown_text(&candidates, manual);
                    self.shift_start(&preview, &text, &sub_text)?;

                    corresponding_count =
                        candidates.corresponding_count.first().copied().unwrap_or(0);
                    preview = text.clone();
                    suffix = sub_text.clone();
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor = candidates.after_cursor.clone();

                    self.refresh_candidates(&mut ipc_service, &candidates.texts, selection_index)?;
                    self.update_pos()?;

                    transition = CompositionState::Composing;
                }
                ClientAction::CloseList => {
                    clause_list_open = false;
                    ipc_service.set_selection(-1)?;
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
                    let texts: Vec<String> =
                        clauses.iter().map(|clause| clause.text.clone()).collect();
                    // 確定を断られても、表示と候補は 1 字にした後のものにする
                    preview = texts.concat();
                    suffix.clear();
                    selection_index = response.selection;
                    clause_list_open = false;
                    candidates.sub_texts = vec![String::new(); response.candidates.len()];
                    candidates.corresponding_count = vec![0; response.candidates.len()];
                    candidates.texts = response.candidates;
                    // 後ろに文節が無ければ、表示している全体を確定する
                    if focus + 1 >= clauses.len() {
                        self.set_clauses(&texts, focus, true, "")?;
                        queue.clear();
                        queue.push_front(ClientAction::EndComposition);
                        transition = CompositionState::None;
                        continue;
                    }
                    // 注目文節までを確定して、後ろの文節の変換を続ける
                    let mut removed = 0;
                    let mut response = None;
                    for _ in 0..=focus {
                        let next = ipc_service.edit_clauses(
                            ClauseAction::CommitFirst,
                            0,
                            String::new(),
                        )?;
                        // server が確定を断ったら、そこで止める
                        if next.clauses.len() + removed + 1 != texts.len() {
                            break;
                        }
                        removed += 1;
                        response = Some(next);
                    }
                    let Some(response) = response else {
                        self.set_clauses(&texts, focus, true, "")?;
                        self.refresh_candidates(
                            &mut ipc_service,
                            &candidates.texts,
                            selection_index,
                        )?;
                        continue;
                    };
                    let committed = texts
                        .iter()
                        .take(removed)
                        .map(String::as_str)
                        .collect::<String>();
                    clauses = response.clauses;
                    let texts: Vec<String> =
                        clauses.iter().map(|clause| clause.text.clone()).collect();
                    focus = 0;
                    preview = texts.concat();
                    suffix.clear();
                    selection_index = response.selection;
                    corresponding_count = 0;
                    clause_list_open = false;
                    unfocused = false;
                    candidates.sub_texts = vec![String::new(); response.candidates.len()];
                    candidates.corresponding_count = vec![0; response.candidates.len()];
                    candidates.texts = response.candidates;
                    self.set_clauses(&texts, focus, true, &committed)?;
                    self.update_pos()?;
                    self.refresh_candidates(&mut ipc_service, &candidates.texts, 0)?;
                }
                ClientAction::CommitHead => {
                    let start = i32::from(!manual);
                    let started =
                        ipc_service.edit_clauses(ClauseAction::Start, start, String::new())?;
                    // 読みを表示しているときは、変換結果でなく読みを確定する
                    let reading_shown = preview == raw_hiragana;
                    // 文節が 1 つなら、表示している全体を確定する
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
                    // server が確定を断ったとき（打ち間違いを直した読みなど）は、何も確定しない
                    let first = if committed.clauses.len() < started.clauses.len() {
                        first
                    } else {
                        String::new()
                    };
                    let response =
                        ipc_service.edit_clauses(ClauseAction::Cancel, 0, String::new())?;

                    clauses.clear();
                    candidates = candidates_from(response.composing_text)?;
                    selection_index = 0;
                    clause_list_open = false;
                    overridden = false;
                    corresponding_count =
                        candidates.corresponding_count.first().copied().unwrap_or(0);
                    (preview, suffix) = shown_text(&candidates, manual);
                    raw_input = candidates.input.clone();
                    raw_hiragana = candidates.hiragana.clone();
                    after_cursor.clear();

                    self.set_text_after(&first, &preview, &suffix)?;
                    self.refresh_candidates(&mut ipc_service, &candidates.texts, 0)?;
                    self.update_pos()?;
                }
                ClientAction::SetTextWithType(_) | ClientAction::CycleKana => {
                    let keys = super::settings::get(&mut ipc_service).keys;
                    let progressive = Template::of(&keys) == Template::MsIme;
                    // 文節を書き換えるのは変換中だけ。打ち切られた変換の文節が残っていても使わない
                    let clause = clauses
                        .get(focus)
                        .filter(|_| composition.state == CompositionState::Converting);
                    let (reading, input, current) = match clause {
                        Some(clause) => (&clause.reading, &clause.input, &clause.text),
                        None => (&raw_hiragana, &raw_input, &preview),
                    };
                    // 続けて押したときに次の形にするのは、F キーで表示している間だけ
                    let shown = overridden.then_some(current.as_str());
                    let text = match &action {
                        ClientAction::SetTextWithType(kind) => {
                            form_text(*kind, reading, input, shown, progressive)
                        }
                        _ => {
                            let kind = match clause {
                                Some(clause) => next_clause_kana(clause),
                                None => next_kana(shown, reading),
                            };
                            form_text(kind, reading, input, None, false)
                        }
                    };

                    if clause.is_some() {
                        queue.push_front(ClientAction::EditClauses(ClauseEdit::SetText(text)));
                        continue;
                    }
                    self.set_text(&text, "")?;
                    // 確定するときに開始位置をずらす長さは、表示している文字列で決まる
                    preview = text;
                    suffix.clear();
                    overridden = true;
                    ipc_service.set_selection(-1)?;
                }
            }
        }

        let text_service = self.borrow()?;
        let mut composition = text_service.borrow_mut_composition()?;

        composition.preview = preview.clone();
        composition.state = transition;
        composition.selection_index = selection_index;
        composition.manual_conversion = manual;
        composition.text_overridden = overridden;
        composition.after_cursor = after_cursor;
        composition.clause_list_open = clause_list_open;
        composition.clauses = clauses;
        composition.unfocused = unfocused;
        composition.focus = focus;
        composition.raw_input = raw_input.clone();
        composition.raw_hiragana = raw_hiragana.clone();
        composition.candidates = candidates;
        composition.suffix = suffix.clone();
        composition.corresponding_count = corresponding_count;

        Ok(())
    }
}
