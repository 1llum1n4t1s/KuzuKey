use std::cmp::{max, min};

use crate::{
    engine::user_action::UserAction,
    extension::VKeyExt as _,
    tsf::factory::{TextServiceFactory, TextServiceFactory_Impl},
};

use super::{
    candidate_page::index_for_number,
    client_action::{ClientAction, SetSelectionType, SetTextType},
    full_width::{to_fullwidth, to_halfwidth},
    input_mode::InputMode,
    ipc_service::Candidates,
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

#[derive(Default, Clone, PartialEq, Debug)]
pub enum CompositionState {
    #[default]
    None,
    Composing,
    Previewing,
    Selecting,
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
                UserAction::Backspace => {
                    if composition.preview.chars().count() == 1 {
                        (
                            CompositionState::None,
                            vec![ClientAction::RemoveText, ClientAction::EndComposition],
                        )
                    } else {
                        (CompositionState::Composing, vec![ClientAction::RemoveText])
                    }
                }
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
                UserAction::Escape => (
                    CompositionState::None,
                    vec![ClientAction::CancelText, ClientAction::EndComposition],
                ),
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
                        vec![ClientAction::SetSelection(
                            if composition.manual_conversion {
                                SetSelectionType::Number(0)
                            } else {
                                SetSelectionType::Down
                            },
                        )],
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
                    vec![ClientAction::SetSelection(
                        if composition.manual_conversion {
                            // ライブ変換を使わないときは、最初の Space で先頭の候補を出す
                            SetSelectionType::Number(0)
                        } else {
                            SetSelectionType::Down
                        },
                    )],
                ),
                UserAction::Function(key) => match key {
                    Function::Six => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::Hiragana)],
                    ),
                    Function::Seven => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::Katakana)],
                    ),
                    Function::Eight => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::HalfKatakana)],
                    ),
                    Function::Nine => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::FullLatin)],
                    ),
                    Function::Ten => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::HalfLatin)],
                    ),
                },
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
                UserAction::Backspace => {
                    if composition.preview.chars().count() == 1 {
                        (
                            CompositionState::None,
                            vec![ClientAction::RemoveText, ClientAction::EndComposition],
                        )
                    } else {
                        (CompositionState::Composing, vec![ClientAction::RemoveText])
                    }
                }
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
                UserAction::Escape => (
                    CompositionState::None,
                    vec![ClientAction::CancelText, ClientAction::EndComposition],
                ),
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
                UserAction::Function(key) => match key {
                    Function::Six => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::Hiragana)],
                    ),
                    Function::Seven => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::Katakana)],
                    ),
                    Function::Eight => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::HalfKatakana)],
                    ),
                    Function::Nine => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::FullLatin)],
                    ),
                    Function::Ten => (
                        CompositionState::Previewing,
                        vec![ClientAction::SetTextWithType(SetTextType::HalfLatin)],
                    ),
                },
                _ => {
                    return Ok(None);
                }
            },
            _ => {
                return Ok(None);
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
        let mut ipc_service = IMEState::get()?
            .ipc_service
            .clone()
            .context("ipc_service is None")?;
        let mut transition = transition;

        self.update_context(&preview)?;

        for action in actions {
            match action {
                ClientAction::StartComposition => {
                    self.start_composition()?;
                    self.update_pos()?;
                    manual = !super::settings::get(&mut ipc_service).live_conversion;
                    overridden = false;
                    // ライブ変換を使わないときは、Space を押すまで候補を出さない
                    if !manual {
                        self.candidate_ui_open(&[], 0)?;
                    }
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
                    ipc_service.set_candidates(vec![])?;
                    ipc_service.clear_text(committed, committed_index)?;
                }
                ClientAction::AppendText(text) => {
                    raw_input.push_str(&text);

                    let text = match mode {
                        InputMode::Kana => to_fullwidth(text, false),
                        InputMode::Latin => text.to_string(),
                    };

                    candidates = ipc_service.append_text(text.clone())?;
                    selection_index = 0;
                    let text = candidates.texts.first().cloned().unwrap_or_default();
                    let sub_text = candidates.sub_texts.first().cloned().unwrap_or_default();
                    let hiragana = candidates.hiragana.clone();

                    corresponding_count =
                        candidates.corresponding_count.first().copied().unwrap_or(0);

                    overridden = false;
                    // ライブ変換を使わないときは、かなのまま表示し、候補は Space まで出さない
                    let (text, sub_text) = if manual {
                        (hiragana.clone(), String::new())
                    } else {
                        (text, sub_text)
                    };
                    preview = text.clone();
                    suffix = sub_text.clone();
                    raw_hiragana = hiragana.clone();

                    self.set_text(&text, &sub_text)?;
                    if manual {
                        self.candidate_ui_close()?;
                    } else {
                        ipc_service.set_candidates(candidates.texts.clone())?;
                        // 一覧を開いていない間は、ui に選択と番号を出させない
                        ipc_service.set_selection(-1)?;
                        self.candidate_ui_update(&candidates.texts, selection_index);
                    }
                }
                ClientAction::CancelText => {
                    // 入力中の文字を文書へ書き込まずに捨てる（EndComposition が確定する前に空にする）
                    self.set_text("", "")?;
                    preview.clear();
                    suffix.clear();
                }
                ClientAction::ShowReading => {
                    self.set_text(&raw_hiragana, "")?;
                    preview = raw_hiragana.clone();
                    suffix.clear();
                    selection_index = 0;
                    overridden = false;
                    self.candidate_ui_close()?;
                    ipc_service.set_selection(-1)?;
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
                    let empty = "".to_string();
                    let text = candidates
                        .texts
                        .get(selection_index as usize)
                        .cloned()
                        .unwrap_or(empty.clone());
                    let sub_text = candidates
                        .sub_texts
                        .get(selection_index as usize)
                        .cloned()
                        .unwrap_or(empty.clone());
                    let hiragana = candidates.hiragana.clone();
                    corresponding_count = candidates
                        .corresponding_count
                        .get(selection_index as usize)
                        .cloned()
                        .unwrap_or(0);

                    overridden = false;
                    let (text, sub_text) = if manual {
                        raw_input.pop();
                        (hiragana.clone(), String::new())
                    } else {
                        raw_input = raw_input
                            .chars()
                            .take(corresponding_count as usize)
                            .collect();
                        (text, sub_text)
                    };
                    preview = text.clone();
                    suffix = sub_text.clone();
                    raw_hiragana = hiragana.clone();

                    self.set_text(&text, &sub_text)?;
                    if manual {
                        self.candidate_ui_close()?;
                    } else {
                        ipc_service.set_candidates(candidates.texts.clone())?;
                        ipc_service.set_selection(-1)?;
                        self.candidate_ui_update(&candidates.texts, selection_index);
                    }
                }
                ClientAction::MoveCursor(_offset) => {
                    // TODO: I'll use azookey-kkc's composingText
                    // self.set_cursor(offset)?;
                    // 変換中の左右キーは入力中に戻るので、選択の表示を消す
                    ipc_service.set_selection(-1)?;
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
                    ipc_service.clear_text(String::new(), 0)?;
                }
                ClientAction::SetSelection(selection) => {
                    let candidates = {
                        let text_service = self.borrow()?;
                        let composition = text_service.borrow_composition()?.clone();
                        let candidates = composition.candidates.clone();
                        candidates
                    };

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

                    if manual {
                        // 最初の変換で、隠していた候補ウィンドウを出す
                        ipc_service.set_candidates(texts.clone())?;
                        self.candidate_ui_open(&texts, selection_index)?;
                    }
                    ipc_service.set_selection(selection_index as i32)?;
                    if !manual {
                        self.candidate_ui_update(&texts, selection_index);
                    }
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
                    // shrink text
                    raw_input.push_str(&text);
                    raw_input = raw_input
                        .chars()
                        .skip(corresponding_count as usize)
                        .collect();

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

                    let text = candidates.texts.first().cloned().unwrap_or_default();
                    let sub_text = candidates.sub_texts.first().cloned().unwrap_or_default();
                    let hiragana = candidates.hiragana.clone();
                    let (text, sub_text) = if manual {
                        (hiragana.clone(), String::new())
                    } else {
                        (text, sub_text)
                    };
                    self.shift_start(&preview, &text)?;

                    corresponding_count =
                        candidates.corresponding_count.first().copied().unwrap_or(0);
                    preview = text.clone();
                    suffix = sub_text.clone();
                    raw_hiragana = hiragana.clone();

                    if manual {
                        self.candidate_ui_close()?;
                    } else {
                        ipc_service.set_candidates(candidates.texts.clone())?;
                        ipc_service.set_selection(-1)?;
                        self.candidate_ui_update(&candidates.texts, selection_index);
                    }
                    self.update_pos()?;

                    transition = CompositionState::Composing;
                }
                ClientAction::SetTextWithType(set_type) => {
                    let text = match set_type {
                        SetTextType::Hiragana => raw_hiragana.clone(),
                        SetTextType::Katakana => to_katakana(&raw_hiragana),
                        SetTextType::HalfKatakana => to_half_katakana(&raw_hiragana),
                        SetTextType::FullLatin => to_fullwidth(&raw_input, true),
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
        composition.raw_input = raw_input.clone();
        composition.raw_hiragana = raw_hiragana.clone();
        composition.candidates = candidates;
        composition.suffix = suffix.clone();
        composition.corresponding_count = corresponding_count;

        Ok(())
    }
}
