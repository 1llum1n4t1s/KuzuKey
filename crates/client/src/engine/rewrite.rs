//! 選択した文章の言い換え。言い換え方の一覧と、選んだ言い換え方の案の受信。
//!
//! 案は runtime の上のタスクが受け取り、`Inbox` に積んで通知する。取り込むのは TSF のスレッドだけ。
//! 文字列は文書の本文なので、ログや `Debug` に中身を出さない。

use std::{
    collections::VecDeque,
    future::Future,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use shared::{
    proto::{CandidateDetail, RewriteStyle, RewriteUpdate},
    rewrite_text::{has_japanese, has_kana, is_break},
};
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::TextServices::ITfRange,
};

use super::{
    composition::{Composition, CompositionState},
    ipc_service::Candidates,
};

/// 受信全体を待つ時間。server の期限（60 秒）より長くする
pub const DEADLINE: Duration = Duration::from_secs(65);

/// 一覧に並べる言い換え方。並びが一覧の順で、後ろに翻訳を足す。
const STYLES: [(RewriteStyle, &str); 4] = [
    (RewriteStyle::Polish, "誤字を直して整える"),
    (RewriteStyle::Polite, "丁寧にする"),
    (RewriteStyle::Casual, "くだけた言い方にする"),
    (RewriteStyle::Concise, "短くする"),
];

const TO_JAPANESE: (RewriteStyle, &str) = (RewriteStyle::Japanese, "日本語に翻訳");
const TO_CHINESE: (RewriteStyle, &str) = (RewriteStyle::Chinese, "中国語に翻訳");
const TO_KOREAN: (RewriteStyle, &str) = (RewriteStyle::Korean, "韓国語に翻訳");
const TO_ENGLISH: (RewriteStyle, &str) = (RewriteStyle::English, "英語に翻訳");
/// 一覧の行数。候補ウィンドウの 1 ページ（`shared::CANDIDATE_PAGE_SIZE`）に収める
const ROWS: usize = STYLES.len() + 1;
const _: () = assert!(ROWS <= shared::CANDIDATE_PAGE_SIZE);

const WAITING: &str = "言い換え中…";
const FAILED: &str = "うまく言い換えられませんでした";
const CORRECT: &str = "直すところは見つかりませんでした";
const SAME: &str = "訳しても同じ文章です";
const NOT_YET: &str = "Enter かクリックで言い換えます";
const TRANSLATING: &str = "翻訳中…";
const NOT_TRANSLATED: &str = "うまく翻訳できませんでした";
const NOT_YET_TRANSLATED: &str = "Enter かクリックで翻訳します";
/// 案が出た直後の確定を無視する時間。待つ間に押した Enter で、見る前に置き換えないため
const SETTLE: Duration = Duration::from_millis(300);

/// 言い換えの対象。確定するまで文書には触れず、composition も作らない。
#[derive(Clone, Debug)]
pub struct Target {
    pub range: ITfRange,
    /// 始めたときのフォーカスの窓
    pub focus: HWND,
    /// 見張りが最後に伝えた位置
    pub rect: Option<RECT>,
}

/// 箱に出す改行。生の CR などは、表示で改行にならない。書き込むのは案のまま
fn shown_breaks(text: &str) -> String {
    text.replace("\r\n", "\n").replace(is_break, "\n")
}

/// クリックを知らせる添字のうち、箱の「置き換える」。
const ACCEPT: isize = -1;

/// 言い換え方ごとの状況。
#[derive(Clone, Default, PartialEq)]
pub enum Outcome {
    #[default]
    None,
    Waiting,
    Ready(String),
    /// 案が原文と同じ
    Unchanged,
    Failed,
}

/// 1 回の言い換え。言い換え方を選び直しても、できた案は残す。
#[derive(Clone, Default)]
pub struct Session {
    /// 一覧の世代。クリックの宛先に付ける
    pub list: u32,
    original: String,
    rows: Vec<(RewriteStyle, &'static str)>,
    outcomes: [Outcome; ROWS],
    /// 最後に案が届いた時刻
    arrived: Option<Instant>,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Session(..)")
    }
}

impl Session {
    pub fn new(list: u32, original: &str, translate_to: RewriteStyle) -> Self {
        Self {
            list,
            original: original.to_string(),
            rows: rows(original, translate_to),
            ..Self::default()
        }
    }

    /// `index` の行の言い換え方と題名。
    fn entry(&self, index: usize) -> Option<(RewriteStyle, &'static str)> {
        self.rows.get(index).copied()
    }

    fn outcome(&self, index: i32) -> Option<&Outcome> {
        self.outcomes.get(usize::try_from(index).ok()?)
    }

    /// 頼むなら、その言い換え方。できているか、待っている間は頼まない。前に頼んだ分は取り消しになる。
    pub fn request(&mut self, index: i32) -> Option<RewriteStyle> {
        let index = usize::try_from(index).ok()?;
        let (style, _) = self.entry(index)?;
        if matches!(
            self.outcomes.get(index)?,
            Outcome::Ready(_) | Outcome::Unchanged | Outcome::Waiting
        ) {
            return None;
        }
        for outcome in &mut self.outcomes {
            if *outcome == Outcome::Waiting {
                *outcome = Outcome::None;
            }
        }
        *self.outcomes.get_mut(index)? = Outcome::Waiting;
        Some(style)
    }

    /// `index` の言い換え方の案。
    pub fn text(&self, index: i32) -> Option<&str> {
        match self.outcome(index)? {
            Outcome::Ready(text) => Some(text),
            _ => None,
        }
    }

    /// 案が出たばかりで、まだ確定させない。
    pub fn is_settling(&self) -> bool {
        self.arrived.is_some_and(|at| at.elapsed() < SETTLE)
    }

    /// 一覧の横の箱。まだ何も頼んでいなければ出さない。
    pub fn detail(&self, index: i32) -> Option<CandidateDetail> {
        if self
            .outcomes
            .iter()
            .all(|outcome| *outcome == Outcome::None)
        {
            return None;
        }
        let (style, title) = self.entry(usize::try_from(index).ok()?)?;
        let [not_yet, waiting, failed, unchanged] = match style {
            RewriteStyle::English
            | RewriteStyle::Japanese
            | RewriteStyle::Chinese
            | RewriteStyle::Korean => [NOT_YET_TRANSLATED, TRANSLATING, NOT_TRANSLATED, SAME],
            _ => [NOT_YET, WAITING, FAILED, CORRECT],
        };
        let (text, acceptable) = match self.outcome(index)? {
            Outcome::None => (not_yet.to_string(), false),
            Outcome::Waiting => (waiting.to_string(), false),
            Outcome::Ready(text) => (shown_breaks(text), true),
            Outcome::Unchanged => (unchanged.to_string(), false),
            Outcome::Failed => (failed.to_string(), false),
        };
        Some(CandidateDetail {
            title: title.to_string(),
            text,
            acceptable,
        })
    }
}

/// 受け取ったもの。
pub enum Update {
    Candidate(RewriteUpdate),
    /// 受信の終わり（正常・失敗・期限切れ・中断）
    Finished,
}

/// タスクから TSF のスレッドへ渡す列。古いジョブが後から積んだ分は、世代で捨てる。
#[derive(Clone, Default)]
pub struct Inbox(Arc<Mutex<VecDeque<(u64, Update)>>>);

impl std::fmt::Debug for Inbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Inbox(..)")
    }
}

impl Inbox {
    fn lock(&self) -> MutexGuard<'_, VecDeque<(u64, Update)>> {
        self.0.lock().unwrap_or_else(|poisoned| {
            self.0.clear_poison();
            poisoned.into_inner()
        })
    }

    pub fn push(&self, generation: u64, update: Update) {
        self.lock().push_back((generation, update));
    }

    /// 積まれた分を全部取り出し、`generation` のものだけを返す。
    pub fn take(&self, generation: u64) -> Vec<Update> {
        self.lock()
            .drain(..)
            .filter_map(|(sent, update)| (sent == generation).then_some(update))
            .collect()
    }
}

/// 実行中の言い換え。捨てると受信を中断する（server は生成を取り消す）。
#[derive(Debug)]
pub struct Job {
    pub generation: u64,
    pub abort: tokio::task::AbortHandle,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

/// 案の流れ。
pub trait Updates: Send {
    fn next_update(&mut self) -> impl Future<Output = Result<Option<RewriteUpdate>, ()>> + Send;
}

impl Updates for tonic::Streaming<RewriteUpdate> {
    async fn next_update(&mut self) -> Result<Option<RewriteUpdate>, ()> {
        self.message().await.map_err(drop)
    }
}

/// 捨てられるときに、受信の終わりを積んで通知する。runtime が止まって（`reconnect` や `discard`）
/// タスクが途中で消えても、「言い換え中」のまま残さない。`Job` を捨てて中断した分は、世代が古いので
/// 取り込まれない。runtime の終了中にも呼ばれるので、panic しないことだけを行う。
struct Ending<N: Fn()> {
    inbox: Inbox,
    generation: u64,
    notify: N,
}

impl<N: Fn()> Drop for Ending<N> {
    fn drop(&mut self) {
        self.inbox.push(self.generation, Update::Finished);
        (self.notify)();
    }
}

/// `open` で始めた流れを終わりまで受け取り、積むたびに `notify` を呼ぶ。
/// 失敗・期限切れ・中断も、`Finished` として積む。
pub fn receive<S: Updates>(
    open: impl Future<Output = Result<S, ()>> + Send,
    inbox: Inbox,
    generation: u64,
    deadline: Duration,
    notify: impl Fn() + Send + Sync,
) -> impl Future<Output = ()> + Send {
    // 一度も実行されずに捨てられても終わりを積むように、タスクの外で作る
    let ending = Ending {
        inbox,
        generation,
        notify,
    };
    async move {
        // フィールドごとではなく、全体をタスクへ移す
        let ending = ending;
        let _ = tokio::time::timeout(deadline, async {
            let mut updates = open.await?;
            while let Some(update) = updates.next_update().await? {
                ending.inbox.push(generation, Update::Candidate(update));
                (ending.notify)();
            }
            Ok::<_, ()>(())
        })
        .await;
    }
}

/// `original` に出す行。`translate_to` は、日本語の文章の翻訳先。
fn rows(original: &str, translate_to: RewriteStyle) -> Vec<(RewriteStyle, &'static str)> {
    // 言い換えの指示は日本語の文章用なので、日本語の無い文章には出さない
    if !has_japanese(original) {
        return vec![TO_JAPANESE];
    }
    let translation = match translate_to {
        // かなの無い漢字だけの文章は、中国語かもしれない
        RewriteStyle::Chinese if !has_kana(original) => return vec![TO_JAPANESE, TO_CHINESE],
        RewriteStyle::Chinese => TO_CHINESE,
        RewriteStyle::Korean => TO_KOREAN,
        _ => TO_ENGLISH,
    };
    STYLES.into_iter().chain([translation]).collect()
}

/// `original` の言い換え方の一覧。
pub fn menu(original: &str, translate_to: RewriteStyle) -> Candidates {
    let texts: Vec<_> = rows(original, translate_to)
        .into_iter()
        .map(|(_, title)| title.to_string())
        .collect();
    let count = texts.len();
    Candidates {
        texts,
        sub_texts: vec![String::new(); count],
        corresponding_count: vec![0; count],
        learned: vec![false; count],
        readings: vec![String::new(); count],
        notes: vec![String::new(); count],
        ..Candidates::default()
    }
}

/// クリックされたもの。
#[derive(Debug, PartialEq)]
pub enum Click {
    /// 言い換え方の行
    Style(i32),
    /// 箱の「置き換える」
    Accept,
}

/// 変換の候補の×を受け付けるなら、その行。取り込み中・古い一覧・覚えていない候補は捨てる。
pub fn accepted_forget(
    busy: bool,
    composition: &Composition,
    generation: u32,
    index: isize,
) -> Option<i32> {
    let converting = matches!(
        composition.state,
        CompositionState::Composing | CompositionState::Previewing | CompositionState::Converting
    );
    let candidates = &composition.candidates;
    if busy || !converting || candidates.list_id() != generation {
        return None;
    }
    let learned = usize::try_from(index)
        .ok()
        .and_then(|index| candidates.learned.get(index));
    (learned == Some(&true)).then(|| i32::try_from(index).ok())?
}

/// 一覧のクリックを受け付けるなら、押されたもの。取り込み中・言い換え中でない・古い一覧・範囲外は捨てる。
pub fn accepted_click(
    busy: bool,
    composition: &Composition,
    generation: u32,
    index: isize,
) -> Option<Click> {
    if busy
        || composition.state != CompositionState::Rewriting
        || composition.rewrite.list != generation
    {
        return None;
    }
    if index < 0 {
        // 押した後に別の行へ動いていれば、見ていた案と違うので捨てる
        let row = i32::try_from(ACCEPT.checked_sub(index)?).ok()?;
        let ready = composition.rewrite.text(row)?;
        return (row == composition.selection_index && !ready.is_empty()).then_some(Click::Accept);
    }
    let listed =
        usize::try_from(index).is_ok_and(|index| index < composition.candidates.texts.len());
    listed.then(|| i32::try_from(index).ok().map(Click::Style))?
}

/// 対象の変化の知らせを受け付けるか。言い換え中でないときと、古い一覧のものは捨てる。
pub fn accepts_leave(composition: &Composition, generation: u32) -> bool {
    composition.state == CompositionState::Rewriting && composition.rewrite.list == generation
}

/// 受け取った分を、待っている言い換え方の案にする。言い換え中でなければ捨てて `false`。
pub fn apply(composition: &mut Composition, updates: Vec<Update>) -> bool {
    if composition.state != CompositionState::Rewriting || updates.is_empty() {
        return false;
    }
    let session = &mut composition.rewrite;
    for update in updates {
        let waiting = session
            .outcomes
            .iter_mut()
            .find(|outcome| **outcome == Outcome::Waiting);
        let Some(waiting) = waiting else {
            continue;
        };
        match update {
            Update::Candidate(update) => {
                *waiting = if update.text == session.original {
                    Outcome::Unchanged
                } else {
                    session.arrived = Some(Instant::now());
                    Outcome::Ready(update.text)
                };
            }
            Update::Finished => *waiting = Outcome::Failed,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    impl Updates for mpsc::Receiver<Result<RewriteUpdate, ()>> {
        async fn next_update(&mut self) -> Result<Option<RewriteUpdate>, ()> {
            self.recv().await.transpose()
        }
    }

    fn update(text: &str) -> RewriteUpdate {
        RewriteUpdate {
            text: text.to_string(),
        }
    }

    fn rewriting() -> Composition {
        Composition {
            state: CompositionState::Rewriting,
            candidates: menu("本文", RewriteStyle::English),
            rewrite: Session::new(7, "本文", RewriteStyle::English),
            ..Composition::default()
        }
    }

    fn run(items: Vec<Result<RewriteUpdate, ()>>, keep_open: bool) -> Vec<Update> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let inbox = Inbox::default();
        runtime.block_on(async {
            let (sender, receiver) = mpsc::channel(8);
            for item in items {
                sender.send(item).await.expect("send");
            }
            let _sender = keep_open.then_some(sender);
            let open = async { Ok(receiver) };
            receive(open, inbox.clone(), 1, Duration::from_millis(50), || {}).await;
        });
        inbox.take(1)
    }

    fn shown(composition: &Composition, index: i32) -> Option<(String, bool)> {
        let detail = composition.rewrite.detail(index)?;
        Some((detail.text, detail.acceptable))
    }

    #[test]
    fn the_box_follows_the_request() {
        for (items, keep_open, text, ready) in [
            (vec![Ok(update("案"))], false, "案", true),
            // 案の後の失敗・期限切れは、案を残す
            (vec![Ok(update("案")), Err(())], false, "案", true),
            (vec![Ok(update("案"))], true, "案", true),
            (vec![], false, FAILED, false),
            (vec![Err(())], false, FAILED, false),
            (vec![], true, FAILED, false),
        ] {
            let mut composition = rewriting();
            assert_eq!(shown(&composition, 1), None);
            let style = composition.rewrite.request(1);
            assert_eq!(style, Some(RewriteStyle::Polite));
            assert_eq!(shown(&composition, 1), Some((WAITING.to_string(), false)));
            assert_eq!(shown(&composition, 0), Some((NOT_YET.to_string(), false)));
            assert!(apply(&mut composition, run(items, keep_open)));
            assert_eq!(shown(&composition, 1), Some((text.to_string(), ready)));
            // できた案は頼み直さず、失敗は頼み直せる
            assert_eq!(composition.rewrite.request(1).is_none(), ready);
        }
    }

    #[test]
    fn the_last_row_translates_to_the_chosen_language() {
        use RewriteStyle::{Chinese, English, Japanese, Korean};
        for (original, to, count, style, title) in [
            ("今日は休みます。", English, 5, English, "英語に翻訳"),
            ("今日は休みます。", Chinese, 5, Chinese, "中国語に翻訳"),
            ("今日は休みます。", Korean, 5, Korean, "韓国語に翻訳"),
            ("今天休息。", Chinese, 2, Chinese, "中国語に翻訳"),
            ("See you soon.", Korean, 1, Japanese, "日本語に翻訳"),
        ] {
            let texts = menu(original, to).texts;
            assert_eq!(texts.len(), count);
            assert_eq!(texts.last().map(String::as_str), Some(title));
            let last = i32::try_from(count).expect("count") - 1;
            let mut session = Session::new(7, original, to);
            assert_eq!(session.request(last), Some(style));
            let detail = session.detail(last).expect("detail");
            assert_eq!(
                (detail.title.as_str(), detail.text.as_str()),
                (title, TRANSLATING)
            );
            assert_eq!(session.request(last + 1), None);
        }
    }

    #[test]
    fn an_unchanged_text_cannot_be_accepted() {
        let mut composition = rewriting();
        composition.rewrite.request(0);
        apply(&mut composition, vec![Update::Candidate(update("本文"))]);
        assert_eq!(shown(&composition, 0), Some((CORRECT.to_string(), false)));
        assert_eq!(composition.rewrite.text(0), None);
        assert_eq!(composition.rewrite.request(0), None);
    }

    #[test]
    fn another_style_replaces_the_waiting_one_and_keeps_the_ready_one() {
        let mut composition = rewriting();
        composition.rewrite.request(0);
        apply(&mut composition, vec![Update::Candidate(update("一"))]);
        composition.rewrite.request(1);
        composition.rewrite.request(2);
        apply(
            &mut composition,
            vec![Update::Candidate(update("三")), Update::Finished],
        );
        let texts = [0, 1, 2].map(|index| composition.rewrite.text(index));
        assert_eq!(texts, [Some("一"), None, Some("三")]);
    }

    #[test]
    fn drops_results_of_another_generation_or_state() {
        let inbox = Inbox::default();
        inbox.push(1, Update::Candidate(update("古い")));
        inbox.push(2, Update::Candidate(update("新しい")));
        let mut composition = rewriting();
        composition.rewrite.request(0);
        assert!(apply(&mut composition, inbox.take(2)));
        assert_eq!(composition.rewrite.text(0), Some("新しい"));
        assert!(inbox.take(1).is_empty());

        composition.rewrite.request(1);
        composition.state = CompositionState::Composing;
        let updates = vec![Update::Candidate(update("案"))];
        assert!(!apply(&mut composition, updates));
        assert_eq!(composition.rewrite.text(1), None);
    }

    #[test]
    fn the_box_shows_every_break_as_a_line_feed() {
        let mut composition = rewriting();
        composition.rewrite.request(0);
        let text = "a\r\nb\rc\u{000B}d\n";
        apply(&mut composition, vec![Update::Candidate(update(text))]);
        assert_eq!(
            shown(&composition, 0),
            Some(("a\nb\nc\nd\n".to_string(), true))
        );
        assert_eq!(composition.rewrite.text(0), Some(text));
    }

    #[test]
    fn ignores_a_leave_of_another_list_or_state() {
        let mut composition = rewriting();
        assert!(accepts_leave(&composition, 7));
        assert!(!accepts_leave(&composition, 6));
        composition.state = CompositionState::None;
        assert!(!accepts_leave(&composition, 7));
    }

    #[test]
    fn clicks_are_checked() {
        let mut composition = rewriting();
        let click = |composition: &Composition, busy, list, index| {
            accepted_click(busy, composition, list, index)
        };
        assert_eq!(click(&composition, false, 7, 4), Some(Click::Style(4)));
        for (busy, list, index) in [(true, 7, 4), (false, 6, 4), (false, 7, 5), (false, 7, -2)] {
            assert_eq!(click(&composition, busy, list, index), None);
        }
        assert_eq!(click(&composition, false, 7, ACCEPT), None);
        composition.rewrite.request(0);
        apply(&mut composition, vec![Update::Candidate(update("案"))]);
        assert_eq!(click(&composition, false, 7, ACCEPT), Some(Click::Accept));
        // 押した行と、今の行が違う
        composition.selection_index = 1;
        assert_eq!(click(&composition, false, 7, ACCEPT), None);
        composition.selection_index = 0;
        composition.state = CompositionState::None;
        assert_eq!(click(&composition, false, 7, ACCEPT), None);
    }
}
