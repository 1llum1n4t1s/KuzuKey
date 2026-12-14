use std::cmp::{max, min};

use crate::{
    engine::user_action::UserAction,
    extension::VKeyExt as _,
    tsf::factory::{TextServiceFactory, TextServiceFactory_Impl},
};

use super::{
    candidate_page::index_for_number,
    client_action::{ClauseEdit, ClientAction, SetSelectionType, SetTextType},
    full_width::{to_fullwidth, to_halfwidth},
    input_mode::InputMode,
    ipc_service::{candidates_from, Candidates, IPCService},
    keymap::{self, Mapped, Modifiers},
    state::IMEState,
    text_util::{to_half_katakana, to_katakana},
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
use shared::proto::edit_clauses_request::Action as ClauseAction;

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
    /// 入力中の文字のうち、カーソルより前の文字数（UTF-16）
    pub caret: i32,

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
        let mapped = if keymap::is_configurable(wparam.0, modifiers, composing) {
            let mut ipc_service = IMEState::get()?
                .ipc_service
                .clone()
                .context("ipc_service is None")?;
            keymap::map(
                &super::settings::get(&mut ipc_service).keys,
                wparam.0,
                modifiers,
                composing,
                mode == InputMode::Kana,
            )
        } else {
            None
        };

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
                UserAction::Enter => {
                    if composition.suffix.is_empty() {
                        (CompositionState::None, vec![ClientAction::EndComposition])
                    } else {
                        (
                            CompositionState::Composing,
                            vec![ClientAction::ShrinkText("".to_string())],
                        )
                    }
                }
                UserAction::Escape => discard(),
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
                UserAction::Space => {
                    let mut actions = vec![ClientAction::EditClauses(ClauseEdit::Start)];
                    // ライブ変換では変換結果が出ているので、最初の Space で次の候補にする
                    if !composition.manual_conversion && !inside {
                        actions.push(ClientAction::EditClauses(ClauseEdit::Next));
                    }
                    (CompositionState::Converting, actions)
                }
                UserAction::Function(key) => (
                    CompositionState::Previewing,
                    at_end(ClientAction::SetTextWithType(set_text_type(key))),
                ),
                _ => {
                    return Ok(None);
                }
            },
            CompositionState::Previewing => match action {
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
                UserAction::Backspace if last_one => discard(),
                UserAction::Backspace => {
                    (CompositionState::Composing, vec![ClientAction::RemoveText])
                }
                UserAction::Delete | UserAction::End => (CompositionState::Previewing, vec![]),
                UserAction::Home => (
                    CompositionState::Composing,
                    vec![ClientAction::MoveCursor(i32::MIN)],
                ),
                UserAction::Enter => {
                    if composition.suffix.is_empty() {
                        (CompositionState::None, vec![ClientAction::EndComposition])
                    } else {
                        (
                            CompositionState::Composing,
                            vec![ClientAction::ShrinkText("".to_string())],
                        )
                    }
                }
                // ライブ変換を使わないときは、変換中の Esc で読みに戻る
                UserAction::Escape if composition.manual_conversion => {
                    (CompositionState::Composing, vec![ClientAction::ShowReading])
                }
                UserAction::Escape => discard(),
                UserAction::Navigation(direction) => match direction {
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
                // 文字を打ったら、今の変換を確定して、次の入力を始める
                let commit_and_type = |text: String| {
                    (
                        CompositionState::Composing,
                        vec![
                            ClientAction::EndComposition,
                            ClientAction::StartComposition,
                            ClientAction::AppendText(text),
                        ],
                    )
                };
                match action {
                    UserAction::Navigation(Navigation::Left) if modifiers.shift => {
                        edit(ClauseEdit::Resize(-1))
                    }
                    UserAction::Navigation(Navigation::Right) if modifiers.shift => {
                        edit(ClauseEdit::Resize(1))
                    }
                    UserAction::Navigation(Navigation::Left) => edit(ClauseEdit::Focus(-1)),
                    UserAction::Navigation(Navigation::Right) => edit(ClauseEdit::Focus(1)),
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
                    UserAction::Escape => (
                        CompositionState::Composing,
                        vec![ClientAction::EditClauses(ClauseEdit::Cancel)],
                    ),
                    UserAction::Backspace if last_one => discard(),
                    UserAction::Backspace => {
                        (CompositionState::Composing, vec![ClientAction::RemoveText])
                    }
                    UserAction::Function(key) => (
                        CompositionState::Previewing,
                        vec![
                            ClientAction::EditClauses(ClauseEdit::Cancel),
                            ClientAction::SetTextWithType(set_text_type(key)),
                        ],
                    ),
                    UserAction::ToggleInputMode => (
                        CompositionState::None,
                        vec![
                            ClientAction::EndComposition,
                            ClientAction::SetIMEMode(InputMode::Latin),
                        ],
                    ),
                    // アプリに渡すと、入力中の文字列が壊れる
                    UserAction::Delete | UserAction::Home | UserAction::End => {
                        (CompositionState::Converting, vec![])
                    }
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
        let mut ipc_service = IMEState::get()?
            .ipc_service
            .clone()
            .context("ipc_service is None")?;
        let mut transition = transition;

        // 左文脈は server が使うときだけ、文書から読んで送る
        if !super::settings::get(&mut ipc_service).skip_context {
            self.update_context()?;
        }

        for action in actions {
            match action {
                ClientAction::StartComposition => {
                    self.start_composition()?;
                    self.update_pos()?;
                    manual = !super::settings::get(&mut ipc_service).live_conversion;
                    overridden = false;
                    self.candidate_ui_open(&[], 0)?;
                }
                ClientAction::EndComposition => {
                    // 入力全体を確定するときだけ、確定した候補を server に伝える（学習に使う）
                    let committed = if suffix.is_empty() && !overridden {
                        preview.clone()
                    } else {
                        String::new()
                    };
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
                    let (request, value) = match edit {
                        ClauseEdit::Start => (ClauseAction::Start, 0),
                        ClauseEdit::Focus(offset) => (ClauseAction::Focus, *offset),
                        ClauseEdit::Resize(offset) => (ClauseAction::Resize, *offset),
                        ClauseEdit::Next => {
                            (ClauseAction::Select, selection_index.saturating_add(1))
                        }
                        ClauseEdit::Previous => (ClauseAction::Select, max(0, selection_index - 1)),
                        ClauseEdit::Choose(index) => (ClauseAction::Select, *index),
                        ClauseEdit::Cancel => (ClauseAction::Cancel, 0),
                    };
                    let response = ipc_service.edit_clauses(request, value)?;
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
                        transition = CompositionState::None;
                        ipc_service.set_candidates(vec![])?;
                        break;
                    }
                    // server はカーソルを末尾へ戻してから分ける
                    let reopen = !after_cursor.is_empty();
                    after_cursor.clear();
                    overridden = false;

                    if *edit == ClauseEdit::Cancel {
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

                    let texts: Vec<String> = response
                        .clauses
                        .into_iter()
                        .map(|clause| clause.text)
                        .collect();
                    let focus = usize::try_from(response.focus).unwrap_or(0);
                    preview = texts.concat();
                    suffix.clear();
                    selection_index = response.selection;
                    corresponding_count = 0;
                    // 候補を選ぶ操作の後は、番号でも選べる
                    clause_list_open = matches!(edit, ClauseEdit::Next | ClauseEdit::Previous);
                    candidates.sub_texts = vec![String::new(); response.candidates.len()];
                    candidates.corresponding_count = vec![0; response.candidates.len()];
                    candidates.texts = response.candidates;

                    self.set_clauses(&texts, focus)?;
                    // カーソルが途中だった間は、候補ウィンドウを閉じている
                    if reopen {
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
                ClientAction::ShrinkText(text) => {
                    let committed = if overridden {
                        String::new()
                    } else {
                        preview.clone()
                    };
                    overridden = false;
                    ipc_service.shrink_text(
                        corresponding_count.clone(),
                        committed,
                        selection_index,
                    )?;
                    let text = match mode {
                        InputMode::Kana => to_fullwidth(text, false),
                        InputMode::Latin => text.to_string(),
                    };
                    candidates = ipc_service.append_text(text)?;
                    selection_index = 0;

                    let (text, sub_text) = shown_text(&candidates, manual);
                    self.shift_start(&preview, &text)?;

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
                ClientAction::SetTextWithType(set_type) => {
                    let text = match set_type {
                        SetTextType::Hiragana => raw_hiragana.clone(),
                        SetTextType::Katakana => to_katakana(&raw_hiragana),
                        SetTextType::HalfKatakana => to_half_katakana(&raw_hiragana),
                        // server が持つ打鍵は全角の記号なので、半角に戻してから全角にする
                        SetTextType::FullLatin => to_fullwidth(&to_halfwidth(&raw_input), true),
                        SetTextType::HalfLatin => to_halfwidth(&raw_input),
                    };

                    self.set_text(&text, "")?;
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
        composition.raw_input = raw_input.clone();
        composition.raw_hiragana = raw_hiragana.clone();
        composition.candidates = candidates;
        composition.suffix = suffix.clone();
        composition.corresponding_count = corresponding_count;

        Ok(())
    }
}
